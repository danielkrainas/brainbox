//! Quizzes: the JSON format, validation and scoring.
//!
//! ```json
//! { "title": "Fractions check", "shuffle": false, "questions": [
//!   { "id": "q1", "type": "single",   "prompt": "…", "choices": ["…", "…"], "answer": 1, "explain": "…" },
//!   { "id": "q2", "type": "multiple", "prompt": "…", "choices": ["…", "…", "…"], "answer": [0, 2] },
//!   { "id": "q3", "type": "text",     "prompt": "…", "answer": ["1/2", "0.5"] }
//! ]}
//! ```
//!
//! The player only ever gets [`QuizView`] (no answers); answers are
//! revealed with the result after the student submits.

use std::collections::HashMap;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::error::{Error, Result};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum QuestionKind {
    /// Pick one choice; `answer` is its index.
    Single,
    /// Pick every right choice; `answer` is a list of indices.
    Multiple,
    /// Type an answer; `answer` is one accepted string or a list of them.
    Text,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Quiz {
    #[serde(default)]
    pub title: Option<String>,
    /// Show questions in a random order.
    #[serde(default)]
    pub shuffle: bool,
    pub questions: Vec<Question>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Question {
    pub id: String,
    #[serde(rename = "type")]
    pub kind: QuestionKind,
    pub prompt: String,
    #[serde(default)]
    pub choices: Vec<String>,
    pub answer: Value,
    #[serde(default)]
    pub explain: Option<String>,
}

/// A quiz as the player sees it before submitting.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct QuizView {
    pub title: Option<String>,
    pub shuffle: bool,
    pub questions: Vec<QuestionView>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct QuestionView {
    pub id: String,
    #[serde(rename = "type")]
    pub kind: QuestionKind,
    pub prompt: String,
    pub choices: Vec<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct QuizResult {
    /// 0-1.
    pub score: f32,
    pub correct: usize,
    pub total: usize,
    pub questions: Vec<QuestionResult>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct QuestionResult {
    pub id: String,
    pub correct: bool,
    /// The right answer, for showing after submitting: choice indices, or
    /// the accepted texts.
    pub answer: Value,
    pub explain: Option<String>,
}

pub fn parse(bytes: &[u8]) -> Result<Quiz> {
    let quiz: Quiz = serde_json::from_slice(bytes).map_err(|e| Error::msg(format!("This quiz file isn't valid: {e}")))?;
    quiz.validate()?;
    Ok(quiz)
}

impl Question {
    fn indices(&self) -> Option<Vec<usize>> {
        match (&self.kind, &self.answer) {
            (QuestionKind::Single, Value::Number(n)) => Some(vec![n.as_u64()? as usize]),
            (QuestionKind::Multiple, Value::Array(a)) => a.iter().map(|v| v.as_u64().map(|n| n as usize)).collect(),
            _ => None,
        }
    }

    fn accepted_texts(&self) -> Option<Vec<String>> {
        match &self.answer {
            Value::String(s) => Some(vec![s.clone()]),
            Value::Array(a) => a.iter().map(|v| v.as_str().map(str::to_string)).collect(),
            _ => None,
        }
    }

    fn check(&self) -> std::result::Result<(), String> {
        if self.prompt.trim().is_empty() {
            return Err("has no prompt".into());
        }
        match self.kind {
            QuestionKind::Single | QuestionKind::Multiple => {
                if self.choices.len() < 2 {
                    return Err("needs at least two choices".into());
                }
                let ix = self.indices().ok_or("\"answer\" must be a choice index (single) or a list of them (multiple)")?;
                if ix.is_empty() || ix.iter().any(|&i| i >= self.choices.len()) {
                    return Err("\"answer\" points at a choice that doesn't exist".into());
                }
            }
            QuestionKind::Text => {
                let t = self.accepted_texts().ok_or("\"answer\" must be a string or a list of strings")?;
                if t.iter().all(|s| s.trim().is_empty()) {
                    return Err("\"answer\" is empty".into());
                }
            }
        }
        Ok(())
    }

    /// Whether `response` (from the player) is right.
    fn is_correct(&self, response: Option<&Value>) -> bool {
        let Some(r) = response else { return false };
        match self.kind {
            QuestionKind::Single => r.as_u64().map(|n| vec![n as usize]) == self.indices(),
            QuestionKind::Multiple => {
                let mut want = self.indices().unwrap_or_default();
                let mut got: Vec<usize> = r.as_array().map(|a| a.iter().filter_map(|v| v.as_u64().map(|n| n as usize)).collect()).unwrap_or_default();
                want.sort_unstable();
                want.dedup();
                got.sort_unstable();
                got.dedup();
                want == got
            }
            QuestionKind::Text => {
                let got = normalise(r.as_str().unwrap_or_default());
                !got.is_empty() && self.accepted_texts().unwrap_or_default().iter().any(|a| normalise(a) == got)
            }
        }
    }
}

/// Case, surrounding space and repeated spaces don't matter.
fn normalise(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ").to_lowercase()
}

impl Quiz {
    pub fn validate(&self) -> Result<()> {
        if self.questions.is_empty() {
            return Err(Error::msg("This quiz has no questions."));
        }
        let mut seen = std::collections::HashSet::new();
        for (i, q) in self.questions.iter().enumerate() {
            let name = if q.id.trim().is_empty() { format!("question {}", i + 1) } else { format!("question \"{}\"", q.id) };
            if q.id.trim().is_empty() || !seen.insert(q.id.as_str()) {
                return Err(Error::msg(format!("{name} needs a unique id")));
            }
            q.check().map_err(|e| Error::msg(format!("Quiz {name} {e}.")))?;
        }
        Ok(())
    }

    pub fn view(&self) -> QuizView {
        QuizView {
            title: self.title.clone(),
            shuffle: self.shuffle,
            questions: self
                .questions
                .iter()
                .map(|q| QuestionView { id: q.id.clone(), kind: q.kind, prompt: q.prompt.clone(), choices: q.choices.clone() })
                .collect(),
        }
    }

    /// Score the player's responses (question id -> index, indices or text).
    pub fn score(&self, responses: &HashMap<String, Value>) -> QuizResult {
        let questions: Vec<QuestionResult> = self
            .questions
            .iter()
            .map(|q| QuestionResult {
                id: q.id.clone(),
                correct: q.is_correct(responses.get(&q.id)),
                answer: q.answer.clone(),
                explain: q.explain.clone(),
            })
            .collect();
        let correct = questions.iter().filter(|q| q.correct).count();
        let total = questions.len();
        QuizResult { score: correct as f32 / total as f32, correct, total, questions }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn quiz() -> Quiz {
        parse(
            br#"{"questions":[
              {"id":"a","type":"single","prompt":"1+1?","choices":["1","2"],"answer":1},
              {"id":"b","type":"multiple","prompt":"Evens?","choices":["2","3","4"],"answer":[2,0]},
              {"id":"c","type":"text","prompt":"Half?","answer":["1/2","0.5"],"explain":"One of two."}]}"#,
        )
        .unwrap()
    }

    #[test]
    fn scores_every_question_type() {
        let q = quiz();
        let all = HashMap::from([("a".into(), json!(1)), ("b".into(), json!([0, 2])), ("c".into(), json!("  1/2 "))]);
        let r = q.score(&all);
        assert_eq!((r.correct, r.total), (3, 3));
        assert!((r.score - 1.0).abs() < f32::EPSILON);

        let some = HashMap::from([("a".into(), json!(0)), ("b".into(), json!([0])), ("c".into(), json!("0.5"))]);
        let r = q.score(&some);
        assert_eq!(r.correct, 1);
        assert_eq!(r.questions[2].explain.as_deref(), Some("One of two."));
        assert_eq!(q.score(&HashMap::new()).correct, 0, "unanswered is wrong");
    }

    #[test]
    fn text_answers_ignore_case_and_spacing() {
        let q = parse(br#"{"questions":[{"id":"x","type":"text","prompt":"Capital of France?","answer":"Paris"}]}"#).unwrap();
        assert_eq!(q.score(&HashMap::from([("x".into(), json!(" paris "))])).correct, 1);
        assert_eq!(q.score(&HashMap::from([("x".into(), json!(""))])).correct, 0);
    }

    #[test]
    fn the_view_has_no_answers() {
        let v = serde_json::to_string(&quiz().view()).unwrap();
        assert!(!v.contains("answer") && !v.contains("explain") && !v.contains("One of two"));
    }

    #[test]
    fn rejects_broken_quizzes() {
        for bad in [
            r#"{"questions":[]}"#,
            r#"{"questions":[{"id":"a","type":"single","prompt":"?","choices":["x"],"answer":0}]}"#,
            r#"{"questions":[{"id":"a","type":"single","prompt":"?","choices":["x","y"],"answer":2}]}"#,
            r#"{"questions":[{"id":"a","type":"multiple","prompt":"?","choices":["x","y"],"answer":1}]}"#,
            r#"{"questions":[{"id":"a","type":"text","prompt":"?","answer":""}]}"#,
            r#"{"questions":[{"id":"a","type":"text","prompt":" ","answer":"x"}]}"#,
            r#"{"questions":[{"id":"a","type":"text","prompt":"?","answer":"x"},{"id":"a","type":"text","prompt":"?","answer":"y"}]}"#,
            r#"{"questions":[{"id":"a","type":"essay","prompt":"?","answer":"x"}]}"#,
        ] {
            assert!(parse(bad.as_bytes()).is_err(), "{bad}");
        }
    }
}
