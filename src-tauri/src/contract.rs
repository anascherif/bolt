use regex::Regex;
use serde::{Deserialize, Serialize};
use std::sync::LazyLock;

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

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Sections {
    #[serde(default)]
    pub role: Option<String>,
    pub task: String,
    #[serde(default)]
    pub goal: Option<String>,
    pub context: Option<String>,
    #[serde(default)]
    pub requirements: Vec<String>,
    #[serde(default)]
    pub constraints: Vec<String>,
    pub output_format: Option<String>,
    pub examples: Option<String>,
    #[serde(default)]
    pub autonomy: Option<String>,
    #[serde(default)]
    pub workflow: Vec<String>,
    #[serde(default)]
    pub quality_bar: Vec<String>,
    #[serde(default)]
    pub completion: Option<String>,
    #[serde(default)]
    pub ask_first: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ChangeKind {
    Structure,
    Clarified,
    FromAnswer,
    FromContext,
    Scaffolding,
    Typo,
    Removed,
    Dropped,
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

pub fn verify_sources(resp: &EnhanceResponse, original: &str, answers: &[Answer], context: Option<&str>) -> Vec<Flag> {
    let conversation = context.map(normalise).unwrap_or_default();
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
        .filter(|(_, c)| matches!(c.kind, ChangeKind::Clarified | ChangeKind::FromAnswer | ChangeKind::FromContext))
        .filter_map(|(i, c)| {
            let (source, missing) = match c.kind {
                ChangeKind::FromContext => (&conversation, "not in the conversation"),
                _ => (&haystack, "not in your text"),
            };
            match &c.source_quote {
                None => Some(Flag { change_index: i, reason: "no quote from your text".into() }),
                Some(q) if q.trim().is_empty() || !source.contains(&normalise(q)) => {
                    Some(Flag { change_index: i, reason: missing.into() })
                }
                Some(_) => None,
            }
        })
        .collect()
}

static FENCED: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?s)```[^\n]*\n(.*?)```").expect("valid fence pattern"));
static VERBATIM: LazyLock<Vec<Regex>> = LazyLock::new(|| {
    [
        r"`([^`\n]+)`",
        r#"(https?://[^\s<>"'`)\]]*[^\s<>"'`)\].,;:!?])"#,
        r"(\[\[SECRET_\d+\]\])",
        r"\b([A-Z][A-Z0-9]{1,9}-\d+)\b",
        r"((?:[A-Za-z]:\\|\.{1,2}/|~/|/)?(?:[\w.-]+[/\\])+[\w.-]*\.[A-Za-z][A-Za-z0-9]{0,7})\b",
    ]
    .iter()
    .map(|p| Regex::new(p).expect("valid verbatim pattern"))
    .collect()
});

fn collapse(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Code, paths, URLs, ticket IDs and secret placeholders from the person's text that the rewrite no longer contains.
/// Whitespace is ignored so re-indented code still counts as kept.
pub fn missing_verbatim(original: &str, output: &str) -> Vec<String> {
    let mut tokens: Vec<String> = FENCED.captures_iter(original).map(|c| c[1].trim().to_string()).collect();
    let prose = FENCED.replace_all(original, " ");
    for re in VERBATIM.iter() {
        tokens.extend(re.captures_iter(&prose).map(|c| c[1].trim().to_string()));
    }
    let output = collapse(output);
    let mut missing: Vec<String> = Vec::new();
    for (i, t) in tokens.iter().enumerate() {
        let covered = tokens[..i].iter().any(|earlier| earlier.contains(t.as_str()));
        if !t.is_empty() && !covered && !output.contains(&collapse(t)) {
            missing.push(t.clone());
        }
    }
    missing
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
    fn dropped_path_is_missing() {
        let m = missing_verbatim("fix src/auth/login.rs and add tests", "<task>\nFix the login.\n</task>");
        assert_eq!(m, vec!["src/auth/login.rs"]);
    }

    #[test]
    fn dropped_placeholder_is_missing() {
        assert_eq!(missing_verbatim("use [[SECRET_1]] as the key", "Use the key."), vec!["[[SECRET_1]]"]);
    }

    #[test]
    fn dropped_url_is_missing() {
        let m = missing_verbatim("call https://api.example.com/v2/users", "Call the users API.");
        assert_eq!(m, vec!["https://api.example.com/v2/users"]);
    }

    #[test]
    fn inline_code_kept_without_backticks_is_not_missing() {
        assert!(missing_verbatim("rename `getUser` to `fetchUser`", "Rename getUser to fetchUser.").is_empty());
    }

    #[test]
    fn reindented_code_block_is_not_missing() {
        let original = "fix this:\n```\nfn a() {\n    1\n}\n```";
        assert!(missing_verbatim(original, "<context>\nfn a() {\n  1\n}\n</context>").is_empty());
    }

    #[test]
    fn dropped_code_block_is_missing() {
        let original = "fix this:\n```\nlet x = y.unwrap();\n```";
        assert_eq!(missing_verbatim(original, "Fix the unwrap."), vec!["let x = y.unwrap();"]);
    }

    #[test]
    fn dropped_ticket_id_is_missing() {
        let m = missing_verbatim("rename getUser (ticket AUTH-12345)", "<task>\nRename getUser.\n</task>");
        assert_eq!(m, vec!["AUTH-12345"]);
    }

    #[test]
    fn kept_ticket_id_and_plain_caps_are_not_missing() {
        assert!(missing_verbatim("fix PRJ-7 in the API, see JIRA", "<task>\nFix PRJ-7.\n</task>").is_empty());
    }

    #[test]
    fn plain_prose_has_nothing_to_keep() {
        assert!(missing_verbatim("build a website and/or an app", "Build a website.").is_empty());
    }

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
        assert!(verify_sources(&r, "print them sorted by context length", &[], None).is_empty());
    }

    #[test]
    fn verify_flags_quote_not_in_text() {
        let r = with_change(ChangeKind::Clarified, Some("it should raise ValueError"));
        let flags = verify_sources(&r, "fix the token check", &[], None);
        assert_eq!(flags.len(), 1);
        assert_eq!(flags[0].change_index, 0);
    }

    #[test]
    fn verify_flags_missing_quote_on_from_answer() {
        let r = with_change(ChangeKind::FromAnswer, None);
        assert_eq!(verify_sources(&r, "x", &[], None).len(), 1);
    }

    #[test]
    fn verify_accepts_quote_from_answer() {
        let r = with_change(ChangeKind::FromAnswer, Some("take orders"));
        let a = Answer { question_id: "q1".into(), question: "Purpose?".into(), text: Some("Take orders online".into()) };
        assert!(verify_sources(&r, "build a site", &[a], None).is_empty());
    }

    #[test]
    fn verify_ignores_structure_and_typo_kinds() {
        let r = parse_response(GOOD).unwrap();
        assert!(verify_sources(&r, "unrelated", &[], None).is_empty());
    }

    #[test]
    fn old_reply_without_craft_fields_parses() {
        let raw = r#"{"status":"enhanced","questions":[],"sections":{"task":"t","context":null,"requirements":[],"constraints":[],"output_format":null,"examples":null,"ask_first":[]},"changes":[]}"#;
        let r = parse_response(raw).unwrap();
        assert_eq!(r.sections.role, None);
        assert!(r.sections.workflow.is_empty());
    }

    #[test]
    fn from_context_kind_parses() {
        let raw = r#"{"status":"enhanced","sections":{"task":"t"},"changes":[{"kind":"from_context","summary":"s","source_quote":"q"}]}"#;
        assert_eq!(parse_response(raw).unwrap().changes[0].kind, ChangeKind::FromContext);
    }
}
