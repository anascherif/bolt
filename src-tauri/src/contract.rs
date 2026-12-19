use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Status {
    NeedsAnswers,
    Enhanced,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Question {
    pub id: String,
    pub text: String,
    #[serde(default)]
    pub why: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Sections {
    pub task: String,
    pub context: Option<String>,
    #[serde(default)]
    pub requirements: Vec<String>,
    #[serde(default)]
    pub constraints: Vec<String>,
    pub output_format: Option<String>,
    pub examples: Option<String>,
    #[serde(default)]
    pub ask_first: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ChangeKind {
    Structure,
    Clarified,
    FromAnswer,
    Scaffolding,
    Typo,
    Removed,
    #[serde(other)]
    Other,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Change {
    pub kind: ChangeKind,
    pub summary: String,
    pub source_quote: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct EnhanceResponse {
    pub status: Status,
    #[serde(default)]
    pub questions: Vec<Question>,
    pub sections: Sections,
    #[serde(default)]
    pub changes: Vec<Change>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Answer {
    pub question_id: String,
    pub question: String,
    pub text: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Flag {
    pub change_index: usize,
    pub reason: String,
}

#[derive(Debug, thiserror::Error)]
pub enum ParseError {
    #[error("no JSON object found")]
    NoObject,
    #[error("invalid JSON: {0}")]
    Invalid(String),
}

pub fn parse_response(raw: &str) -> Result<EnhanceResponse, ParseError> {
    let start = raw.find('{').ok_or(ParseError::NoObject)?;
    let end = raw.rfind('}').ok_or(ParseError::NoObject)?;
    if end < start {
        return Err(ParseError::NoObject);
    }
    serde_json::from_str(&raw[start..=end]).map_err(|e| ParseError::Invalid(e.to_string()))
}

fn normalise(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ").to_lowercase()
}

pub fn verify_sources(resp: &EnhanceResponse, original: &str, answers: &[Answer]) -> Vec<Flag> {
    let mut haystack = normalise(original);
    for a in answers {
        if let Some(t) = &a.text {
            haystack.push_str(" \u{1f} ");
            haystack.push_str(&normalise(t));
        }
    }
    resp.changes
        .iter()
        .enumerate()
        .filter(|(_, c)| matches!(c.kind, ChangeKind::Clarified | ChangeKind::FromAnswer))
        .filter_map(|(i, c)| match &c.source_quote {
            None => Some(Flag { change_index: i, reason: "no quote from your text".into() }),
            Some(q) if q.trim().is_empty() || !haystack.contains(&normalise(q)) => {
                Some(Flag { change_index: i, reason: "not in your text".into() })
            }
            Some(_) => None,
        })
        .collect()
}

#[cfg(test)]
pub mod fixtures {
    pub const GOOD: &str = r#"{"status":"enhanced","questions":[],"sections":{"task":"Fix it.","context":null,"requirements":["Run cargo test after fixing the bug."],"constraints":[],"output_format":null,"examples":null,"ask_first":[]},"changes":[{"kind":"typo","summary":"dont -> do not","source_quote":"dont"}]}"#;
}

#[cfg(test)]
mod tests {
    use super::fixtures::GOOD;
    use super::*;

    #[test]
    fn parses_plain_json() {
        assert_eq!(parse_response(GOOD).unwrap().status, Status::Enhanced);
    }

    #[test]
    fn parses_fenced_json_with_prose() {
        let raw = format!("Here you go:\n```json\n{GOOD}\n```\nDone.");
        assert_eq!(parse_response(&raw).unwrap().sections.task, "Fix it.");
    }

    #[test]
    fn no_object_is_error() {
        assert!(matches!(parse_response("sorry"), Err(ParseError::NoObject)));
    }

    #[test]
    fn duplicate_key_is_invalid() {
        let raw = r#"{"status":"enhanced","status":"enhanced","sections":{"task":"x"}}"#;
        assert!(matches!(parse_response(raw), Err(ParseError::Invalid(_))));
    }

    #[test]
    fn unknown_change_kind_is_tolerated() {
        let raw = GOOD.replace(r#""kind":"typo""#, r#""kind":"weird""#);
        assert_eq!(parse_response(&raw).unwrap().changes[0].kind, ChangeKind::Other);
    }

    fn with_change(kind: ChangeKind, quote: Option<&str>) -> EnhanceResponse {
        let mut r = parse_response(GOOD).unwrap();
        r.changes = vec![Change { kind, summary: "s".into(), source_quote: quote.map(String::from) }];
        r
    }

    #[test]
    fn verify_accepts_quote_ignoring_case_and_spacing() {
        let r = with_change(ChangeKind::Clarified, Some("Sorted  by context LENGTH"));
        assert!(verify_sources(&r, "print them sorted by context length", &[]).is_empty());
    }

    #[test]
    fn verify_flags_quote_not_in_text() {
        let r = with_change(ChangeKind::Clarified, Some("it should raise ValueError"));
        let flags = verify_sources(&r, "fix the token check", &[]);
        assert_eq!(flags.len(), 1);
        assert_eq!(flags[0].change_index, 0);
    }

    #[test]
    fn verify_flags_missing_quote_on_from_answer() {
        let r = with_change(ChangeKind::FromAnswer, None);
        assert_eq!(verify_sources(&r, "x", &[]).len(), 1);
    }

    #[test]
    fn verify_accepts_quote_from_answer() {
        let r = with_change(ChangeKind::FromAnswer, Some("take orders"));
        let a = Answer { question_id: "q1".into(), question: "Purpose?".into(), text: Some("Take orders online".into()) };
        assert!(verify_sources(&r, "build a site", &[a]).is_empty());
    }

    #[test]
    fn verify_ignores_structure_and_typo_kinds() {
        let r = parse_response(GOOD).unwrap();
        assert!(verify_sources(&r, "unrelated", &[]).is_empty());
    }
}
