//! Per-student progress, stored locally in `progress/<studentId>.json`.
//!
//! The player reports what happened ([`Report`]); whether that completes the
//! module is decided here from the module's completion rule, so every type
//! of module is judged the same way.
//!
//! Each student file also keeps an event log (opened / attempt / completed)
//! holding only what an anonymous progress event may carry: the module's id
//! in its catalog, the catalog URL, score/completion and a timestamp. The
//! student's UUID is the file's name. Names never go in here.

use std::collections::BTreeMap;
use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::error::{Error, Result};
use crate::util::{now, write_atomic};
use crate::module::{CompletionMode, Module, ModuleKind};

pub const DIR: &str = "progress";
/// Oldest events are dropped past this many per student.
const MAX_EVENTS: usize = 5000;
/// One report can add at most this much time (a forgotten open window
/// shouldn't count as hours of learning).
const MAX_TIME_PER_REPORT: u64 = 60 * 60;

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StudentProgress {
    #[serde(default)]
    pub modules: BTreeMap<String, ModuleProgress>,
    #[serde(default)]
    pub events: Vec<Event>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Status {
    InProgress,
    /// A printable handed in, waiting for an admin to grade it.
    Submitted,
    Completed,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ModuleProgress {
    pub status: Status,
    /// How far through, 0-1 (the furthest point reached).
    pub progress: f32,
    pub first_opened_at: u64,
    pub last_opened_at: u64,
    #[serde(default)]
    pub completed_at: Option<u64>,
    #[serde(default)]
    pub opens: u32,
    /// Scored attempts (quizzes, scored HTML modules).
    #[serde(default)]
    pub attempts: u32,
    #[serde(default)]
    pub last_score: Option<f32>,
    #[serde(default)]
    pub best_score: Option<f32>,
    #[serde(default)]
    pub time_spent_secs: u64,
    /// Printables: when it was last handed in, and graded.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub submitted_at: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub graded_at: Option<u64>,
    /// The admin's note to the student with the last grade. Kept on this
    /// computer only (never in events).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub grade_note: Option<String>,
    // Context, for the dashboard and events.
    pub catalog_url: String,
    pub module_id: String,
    #[serde(default)]
    pub module_version: String,
    pub title: String,
    #[serde(rename = "type")]
    pub kind: ModuleKind,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum EventKind {
    Opened,
    Attempt,
    Completed,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Event {
    pub id: String,
    pub at: u64,
    pub kind: EventKind,
    /// The module's id within its catalog.
    pub module_id: String,
    pub catalog_url: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub score: Option<f32>,
    /// 0-1.
    pub completion: f32,
    /// Delivered to the progress-sharing endpoint (see `sync`).
    #[serde(default)]
    pub sent: bool,
}

/// What the player saw happen.
#[derive(Debug, Clone, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum Report {
    /// The module was opened.
    Opened,
    /// Partway through (0-1): video position, an HTML module's progress.
    Progress { value: f32 },
    /// Reached the end: read/watched it all, submitted a quiz (with its
    /// score), or an HTML module said it's complete (score optional).
    Finished {
        #[serde(default)]
        score: Option<f32>,
    },
    /// The student says they're done (manual-completion modules).
    MarkDone,
    /// The student has handed in a printable for grading.
    HandIn,
    /// Time spent since the last report.
    Time { secs: u64 },
}

/// The module a report is about.
pub struct Subject<'a> {
    pub key: &'a str,
    pub module: &'a Module,
    pub catalog_url: &'a str,
}

impl StudentProgress {
    pub fn load(path: &Path) -> StudentProgress {
        match std::fs::read(path) {
            Ok(bytes) => serde_json::from_slice(&bytes).unwrap_or_else(|e| {
                log::warn!("{} is corrupt ({e}); starting fresh", path.display());
                let _ = std::fs::rename(path, path.with_extension("json.corrupt"));
                StudentProgress::default()
            }),
            Err(_) => StudentProgress::default(),
        }
    }

    pub fn save(&self, path: &Path) -> Result<()> {
        write_atomic(path, &serde_json::to_vec_pretty(self)?)
    }

    /// Apply a report. Returns the module's progress afterwards.
    pub fn apply(&mut self, s: &Subject, report: Report) -> Result<&ModuleProgress> {
        let at = now();
        let rule = s.module.completion();
        if matches!(report, Report::MarkDone) && rule.mode != CompletionMode::Manual {
            return Err(Error::msg("This module is completed by working through it, not by marking it done."));
        }
        if matches!(report, Report::HandIn) && rule.mode != CompletionMode::Graded {
            return Err(Error::msg("Only printables that a grown-up grades are handed in."));
        }
        let mut events = Vec::new();
        let p = self.entry(s, at);
        let mut complete = false;
        match report {
            Report::Opened => {
                p.opens += 1;
                p.last_opened_at = at;
                events.push((EventKind::Opened, None));
            }
            Report::Progress { value } => {
                if value.is_finite() {
                    p.progress = p.progress.max(value.clamp(0.0, 1.0));
                }
            }
            Report::Finished { score } => {
                let score = score.filter(|s| s.is_finite()).map(|s| s.clamp(0.0, 1.0));
                if let Some(sc) = score {
                    p.attempts += 1;
                    p.last_score = Some(sc);
                    p.best_score = Some(p.best_score.map_or(sc, |b| b.max(sc)));
                    events.push((EventKind::Attempt, Some(sc)));
                }
                complete = match rule.mode {
                    CompletionMode::View | CompletionMode::Reported => true,
                    CompletionMode::Score => match (rule.pass, score) {
                        (Some(pass), Some(sc)) => sc + 1e-6 >= pass,
                        (None, _) => true,
                        (Some(_), None) => false,
                    },
                    CompletionMode::Manual | CompletionMode::Graded => false,
                };
                if !complete {
                    p.progress = p.progress.max(if rule.mode == CompletionMode::Score { 0.5 } else { 1.0 });
                }
            }
            Report::MarkDone => complete = true,
            Report::HandIn => {
                p.submitted_at = Some(at);
                p.progress = p.progress.max(0.5);
                if p.status != Status::Completed {
                    p.status = Status::Submitted;
                }
            }
            Report::Time { secs } => p.time_spent_secs += secs.min(MAX_TIME_PER_REPORT),
        }
        self.finish(s, at, complete, events);
        Ok(&self.modules[s.key])
    }

    /// An admin grading a printable: `score` 0-1, or `None` to accept it
    /// without a score. It's complete unless the rule's `pass` isn't met,
    /// in which case it goes back to the student to try again. Works
    /// whether or not the student pressed "hand in".
    pub fn grade(&mut self, s: &Subject, score: Option<f32>, note: Option<String>) -> Result<&ModuleProgress> {
        if s.module.kind != ModuleKind::Printable {
            return Err(Error::msg("Only printables are graded."));
        }
        let score = match score {
            Some(sc) if !sc.is_finite() || !(0.0..=1.0).contains(&sc) => return Err(Error::msg("The score must be between 0% and 100%.")),
            other => other,
        };
        let at = now();
        let rule = s.module.completion();
        let mut events = Vec::new();
        let p = self.entry(s, at);
        if let Some(sc) = score {
            p.attempts += 1;
            p.last_score = Some(sc);
            p.best_score = Some(p.best_score.map_or(sc, |b| b.max(sc)));
            events.push((EventKind::Attempt, Some(sc)));
        }
        p.graded_at = Some(at);
        p.grade_note = note.map(|n| n.trim().chars().take(2000).collect::<String>()).filter(|n| !n.is_empty());
        let complete = match (rule.mode, rule.pass, score) {
            (CompletionMode::Graded, Some(pass), Some(sc)) => sc + 1e-6 >= pass,
            _ => true,
        };
        if !complete && p.status != Status::Completed {
            p.status = Status::InProgress;
        }
        self.finish(s, at, complete, events);
        Ok(&self.modules[s.key])
    }

    /// A module's progress record, created on first use, with its context
    /// kept current.
    fn entry(&mut self, s: &Subject, at: u64) -> &mut ModuleProgress {
        let p = self.modules.entry(s.key.to_string()).or_insert_with(|| ModuleProgress {
            status: Status::InProgress,
            progress: 0.0,
            first_opened_at: at,
            last_opened_at: at,
            completed_at: None,
            opens: 0,
            attempts: 0,
            last_score: None,
            best_score: None,
            time_spent_secs: 0,
            submitted_at: None,
            graded_at: None,
            grade_note: None,
            catalog_url: String::new(),
            module_id: String::new(),
            module_version: String::new(),
            title: String::new(),
            kind: s.module.kind,
        });
        // Keep the context current.
        p.catalog_url = s.catalog_url.to_string();
        p.module_id = s.module.id.clone();
        p.module_version = s.module.version.clone();
        p.title = s.module.title.clone();
        p.kind = s.module.kind;
        p
    }

    /// Mark completion and log events.
    fn finish(&mut self, s: &Subject, at: u64, complete: bool, mut events: Vec<(EventKind, Option<f32>)>) {
        let p = self.modules.get_mut(s.key).expect("entry() made it");
        if complete && p.status != Status::Completed {
            p.status = Status::Completed;
            p.completed_at = Some(at);
            events.push((EventKind::Completed, p.best_score));
        }
        if p.status == Status::Completed {
            p.progress = 1.0;
        }

        let completion = p.progress;
        for (kind, score) in events.drain(..) {
            self.events.push(Event {
                id: uuid::Uuid::new_v4().to_string(),
                at,
                kind,
                module_id: s.module.id.clone(),
                catalog_url: s.catalog_url.to_string(),
                score,
                completion,
                sent: false,
            });
        }
        if self.events.len() > MAX_EVENTS {
            let extra = self.events.len() - MAX_EVENTS;
            self.events.drain(..extra);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn module(json: &str) -> Module {
        crate::catalog::parse(format!(r#"{{"modules":[{json}]}}"#).as_bytes()).unwrap().modules.remove(0)
    }

    fn apply(p: &mut StudentProgress, m: &Module, r: Report) -> Result<ModuleProgress> {
        p.apply(&Subject { key: "s:m", module: m, catalog_url: "https://x/catalog.json" }, r).cloned()
    }

    #[test]
    fn articles_complete_when_read_to_the_end() {
        let m = module(r#"{"id":"m","title":"T","type":"article","entry":"a.md"}"#);
        let mut p = StudentProgress::default();
        assert_eq!(apply(&mut p, &m, Report::Opened).unwrap().status, Status::InProgress);
        let done = apply(&mut p, &m, Report::Finished { score: None }).unwrap();
        assert_eq!(done.status, Status::Completed);
        assert_eq!(done.progress, 1.0);
        let kinds: Vec<_> = p.events.iter().map(|e| e.kind).collect();
        assert_eq!(kinds, [EventKind::Opened, EventKind::Completed]);
        assert_eq!(p.events[1].module_id, "m");
    }

    #[test]
    fn quizzes_need_the_pass_mark() {
        let m = module(r#"{"id":"m","title":"T","type":"quiz","entry":"q.json","completion":{"mode":"score","pass":0.75}}"#);
        let mut p = StudentProgress::default();
        let r = apply(&mut p, &m, Report::Finished { score: Some(0.5) }).unwrap();
        assert_eq!((r.status, r.attempts, r.best_score), (Status::InProgress, 1, Some(0.5)));
        let r = apply(&mut p, &m, Report::Finished { score: Some(0.75) }).unwrap();
        assert_eq!((r.status, r.attempts, r.best_score), (Status::Completed, 2, Some(0.75)));
        // A worse later attempt doesn't undo anything.
        let r = apply(&mut p, &m, Report::Finished { score: Some(0.25) }).unwrap();
        assert_eq!((r.status, r.last_score, r.best_score), (Status::Completed, Some(0.25), Some(0.75)));
        assert_eq!(p.events.iter().filter(|e| e.kind == EventKind::Completed).count(), 1);
    }

    #[test]
    fn manual_modules_are_marked_done() {
        let ext = module(r#"{"id":"m","title":"T","type":"external","entry":"https://x/page"}"#);
        let mut p = StudentProgress::default();
        assert_eq!(apply(&mut p, &ext, Report::Finished { score: None }).unwrap().status, Status::InProgress);
        assert_eq!(apply(&mut p, &ext, Report::MarkDone).unwrap().status, Status::Completed);

        let article = module(r#"{"id":"m","title":"T","type":"article","entry":"a.md"}"#);
        assert!(apply(&mut StudentProgress::default(), &article, Report::MarkDone).is_err());
    }

    #[test]
    fn printables_are_handed_in_and_graded() {
        let m = module(r#"{"id":"m","title":"T","type":"printable","entry":"w.pdf","completion":{"mode":"graded","pass":0.7}}"#);
        let sub = Subject { key: "s:m", module: &m, catalog_url: "https://x/catalog.json" };
        let mut p = StudentProgress::default();
        assert!(apply(&mut p, &m, Report::MarkDone).is_err(), "students can't mark it done");
        let r = apply(&mut p, &m, Report::HandIn).unwrap();
        assert_eq!((r.status, r.submitted_at.is_some()), (Status::Submitted, true));

        // Below the pass mark: back to the student, with the note.
        let r = p.grade(&sub, Some(0.5), Some("  Check question 3 ".into())).unwrap().clone();
        assert_eq!((r.status, r.last_score, r.grade_note.as_deref()), (Status::InProgress, Some(0.5), Some("Check question 3")));
        apply(&mut p, &m, Report::HandIn).unwrap();
        let r = p.grade(&sub, Some(0.9), None).unwrap().clone();
        assert_eq!((r.status, r.best_score, r.attempts, r.grade_note), (Status::Completed, Some(0.9), 2, None));
        // Handing in again after it's done doesn't undo it.
        assert_eq!(apply(&mut p, &m, Report::HandIn).unwrap().status, Status::Completed);
        let kinds: Vec<_> = p.events.iter().map(|e| e.kind).collect();
        assert_eq!(kinds, [EventKind::Attempt, EventKind::Attempt, EventKind::Completed]);
        assert!(!serde_json::to_string(&p.events).unwrap().contains("question 3"), "notes stay local");

        // Accepting without a score completes it; bad scores and other types are refused.
        let mut q = StudentProgress::default();
        assert_eq!(q.grade(&sub, None, None).unwrap().status, Status::Completed);
        assert!(q.grade(&sub, Some(1.5), None).is_err());
        let art = module(r#"{"id":"m","title":"T","type":"article","entry":"a.md"}"#);
        assert!(q.grade(&Subject { key: "s:a", module: &art, catalog_url: "" }, Some(1.0), None).is_err());
        assert!(apply(&mut q, &art, Report::HandIn).is_err());
    }

    #[test]
    fn progress_and_time_are_bounded() {
        let m = module(r#"{"id":"m","title":"T","type":"video","entry":"v.mp4"}"#);
        let mut p = StudentProgress::default();
        apply(&mut p, &m, Report::Progress { value: 0.6 }).unwrap();
        apply(&mut p, &m, Report::Progress { value: 0.3 }).unwrap();
        let r = apply(&mut p, &m, Report::Progress { value: f32::NAN }).unwrap();
        assert_eq!(r.progress, 0.6, "keeps the furthest point");
        let r = apply(&mut p, &m, Report::Time { secs: 10 * 3600 }).unwrap();
        assert_eq!(r.time_spent_secs, MAX_TIME_PER_REPORT);
        let r = apply(&mut p, &m, Report::Finished { score: Some(7.0) }).unwrap();
        assert_eq!(r.best_score, Some(1.0), "scores are clamped");
    }

    #[test]
    fn events_carry_no_names() {
        let m = module(r#"{"id":"m","title":"Secret title","type":"article","entry":"a.md"}"#);
        let mut p = StudentProgress::default();
        apply(&mut p, &m, Report::Opened).unwrap();
        let json = serde_json::to_string(&p.events).unwrap();
        assert!(!json.contains("Secret title"));
    }
}
