use crate::backends::{Chain, ChainError, Quota};
use crate::cache::{ResultCache, cache_key};
use crate::config::Config;
use crate::context::{ConversationContext, Stage};
use crate::contract::{Answer, Change, ChangeKind, EnhanceResponse, Flag, Question, Status, missing_verbatim, verify_sources};
use crate::redact::{Redacted, redact};
use crate::render::{WORKING_RULES, adds_working_rules, render, strip_suggestions};
use serde::Serialize;
use std::sync::{Arc, Mutex};

pub const PROMPT_VERSION: &str = "v4.1";
pub static SYSTEM_PROMPT: &str = include_str!("../../prompts/enhancer.v4.md");
pub const MAX_INPUT_CHARS: usize = 12_000;

#[derive(Debug, Clone)]
pub struct EnhanceInput {
    pub original: String,
    pub answers: Vec<Answer>,
    pub context: Option<ConversationContext>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum EnhanceOutcome {
    Questions {
        questions: Vec<Question>,
    },
    Result {
        text: String,
        changes: Vec<Change>,
        flags: Vec<Flag>,
        backend: String,
        model: String,
        from_cache: bool,
        quota: Option<Quota>,
        context_label: Option<String>,
    },
}

#[derive(Debug, thiserror::Error)]
pub enum EnhanceError {
    #[error("empty input")]
    Empty,
    #[error("input is over 12,000 characters")]
    TooLong,
    #[error(transparent)]
    AllFailed(#[from] ChainError),
}

struct Done {
    backend: String,
    model: String,
    quota: Option<Quota>,
    from_cache: bool,
    context_label: Option<String>,
}

pub struct Enhancer {
    chain: Chain,
    cache: Mutex<ResultCache>,
    config: Config,
    system: Arc<str>,
}

fn user_message(prompt: &str, context: Option<&str>, answers: &[Answer], ask_questions: bool) -> String {
    let mut msg = format!("<user_prompt>{prompt}</user_prompt>");
    if let Some(block) = context {
        msg.push('\n');
        msg.push_str(block);
    }
    let answered: Vec<_> = answers.iter().filter_map(|a| a.text.as_ref().map(|t| (a, t))).collect();
    if !answered.is_empty() {
        msg.push_str("\n<answers>\n");
        for (a, t) in answered {
            msg.push_str(&format!("<answer question=\"{}\">{}</answer>\n", a.question, t));
        }
        msg.push_str("</answers>");
    }
    if !ask_questions {
        msg.push_str("\nDo not ask questions; put anything missing in ask_first.");
    }
    msg
}

fn restore_change(r: &Redacted, c: &Change) -> Change {
    Change {
        kind: c.kind.clone(),
        summary: r.restore(&c.summary),
        source_quote: c.source_quote.as_ref().map(|q| r.restore(q)),
    }
}

impl Enhancer {
    pub fn new(chain: Chain, cache: ResultCache, config: Config) -> Self {
        Self { chain, cache: Mutex::new(cache), config, system: Arc::from(SYSTEM_PROMPT) }
    }

    pub async fn enhance(&self, input: &EnhanceInput) -> Result<EnhanceOutcome, EnhanceError> {
        if input.original.trim().is_empty() {
            return Err(EnhanceError::Empty);
        }
        if input.original.chars().count() > MAX_INPUT_CHARS {
            return Err(EnhanceError::TooLong);
        }
        let mut redacted = redact(&input.original);
        let prompt = redacted.text.clone();
        let answers: Vec<Answer> = input
            .answers
            .iter()
            .map(|a| Answer { text: a.text.as_ref().map(|t| redacted.redact_more(t)), ..a.clone() })
            .collect();
        let context = input.context.as_ref().filter(|c| !c.is_empty());
        let block = context.map(|c| redacted.redact_more(&c.to_block()));
        let follow_up = context.is_some_and(|c| c.stage == Stage::FollowUp);
        let message = user_message(&prompt, block.as_deref(), &answers, self.config.ask_questions);
        let key = cache_key(&message, &answers, &self.config.fingerprint(), PROMPT_VERSION);

        let cached = self.cache.lock().expect("cache lock").get(&key);
        let (mut response, backend, model, quota, from_cache) = match cached {
            Some(r) => (r, "cache".to_string(), String::new(), None, true),
            None => {
                let ok = self.chain.run(self.system.clone(), message).await?;
                (ok.response, ok.backend, ok.model, ok.quota, false)
            }
        };

        response.questions.truncate(self.config.max_questions);
        let wants_questions = response.status == Status::NeedsAnswers
            && !response.questions.is_empty()
            && input.answers.is_empty()
            && self.config.ask_questions;
        // Mid-conversation the answers are usually in the conversation already; the assistant can ask if not.
        if wants_questions && follow_up {
            for q in response.questions.drain(..) {
                if !response.sections.ask_first.contains(&q.text) {
                    response.sections.ask_first.push(q.text);
                }
            }
        } else if wants_questions {
            return Ok(EnhanceOutcome::Questions { questions: response.questions });
        }
        if !from_cache {
            self.cache.lock().expect("cache lock").put(key, response.clone());
        }
        let done = Done { backend, model, quota, from_cache, context_label: context.map(ConversationContext::label) };
        Ok(self.finish(response, &redacted, &prompt, block.as_deref(), &answers, done))
    }

    fn finish(
        &self,
        mut response: EnhanceResponse,
        redacted: &Redacted,
        prompt: &str,
        context: Option<&str>,
        answers: &[Answer],
        done: Done,
    ) -> EnhanceOutcome {
        for a in answers.iter().filter(|a| a.text.is_none()) {
            if !response.sections.ask_first.contains(&a.question) {
                response.sections.ask_first.push(a.question.clone());
            }
        }
        response.sections = strip_suggestions(response.sections);
        let mut flags = verify_sources(&response, prompt, answers, context);
        let rendered = render(&response.sections, self.config.output_format, self.config.working_rules);
        let mut changes: Vec<Change> = response.changes.iter().map(|c| restore_change(redacted, c)).collect();
        for token in missing_verbatim(prompt, &rendered) {
            flags.push(Flag { change_index: changes.len(), reason: "dropped".into() });
            let token = redacted.restore(&token);
            changes.push(Change {
                kind: ChangeKind::Dropped,
                summary: "Missing from the result".into(),
                source_quote: Some(token),
            });
        }
        let text = redacted.restore(&rendered);
        if adds_working_rules(&response.sections, self.config.working_rules) {
            changes.extend(WORKING_RULES.iter().map(|rule| Change {
                kind: ChangeKind::Scaffolding,
                summary: format!("Added: {rule}"),
                source_quote: None,
            }));
        }
        let Done { backend, model, quota, from_cache, context_label } = done;
        EnhanceOutcome::Result { text, changes, flags, backend, model, from_cache, quota, context_label }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::backends::testing::FakeBackend;
    use crate::context::{ConversationContext, Stage};
    use serde_json::json;
    use std::path::PathBuf;
    use std::sync::Arc;

    fn temp_cache(name: &str) -> ResultCache {
        let dir: PathBuf = std::env::temp_dir().join(format!("pe-enh-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        ResultCache::load(dir.join("cache.json"), 200)
    }

    fn reply(status: &str, questions: usize, task: &str, changes: serde_json::Value) -> String {
        let qs: Vec<_> = (0..questions).map(|i| json!({"id": format!("q{i}"), "text": format!("Question {i}?"), "why": "w"})).collect();
        json!({
            "status": status,
            "questions": qs,
            "sections": {"task": task, "context": null, "requirements": [], "constraints": [], "output_format": null, "examples": null, "ask_first": []},
            "changes": changes
        })
        .to_string()
    }

    fn enhancer(name: &str, fake: &Arc<FakeBackend>, config: Config) -> Enhancer {
        Enhancer::new(Chain::new(vec![Box::new(fake.clone())]), temp_cache(name), config)
    }

    fn input(text: &str) -> EnhanceInput {
        EnhanceInput { original: text.into(), answers: vec![], context: None }
    }

    fn no_rules() -> Config {
        Config { working_rules: false, ..Config::default() }
    }

    #[tokio::test]
    async fn empty_input_rejected_without_call() {
        let fake = Arc::new(FakeBackend::new("f", vec![]));
        let e = enhancer("empty", &fake, Config::default());
        assert!(matches!(e.enhance(&input("  \n")).await, Err(EnhanceError::Empty)));
        assert_eq!(fake.calls(), 0);
    }

    #[tokio::test]
    async fn too_long_rejected_without_call() {
        let fake = Arc::new(FakeBackend::new("f", vec![]));
        let e = enhancer("long", &fake, Config::default());
        assert!(matches!(e.enhance(&input(&"é".repeat(12_001))).await, Err(EnhanceError::TooLong)));
        assert_eq!(fake.calls(), 0);
    }

    #[tokio::test]
    async fn exactly_max_length_is_accepted() {
        let fake = Arc::new(FakeBackend::new("f", vec![Ok(reply("enhanced", 0, "t", json!([])))]));
        let e = enhancer("maxlen", &fake, no_rules());
        assert!(e.enhance(&input(&"é".repeat(12_000))).await.is_ok());
    }

    #[tokio::test]
    async fn secret_never_reaches_backend_and_is_restored() {
        let fake = Arc::new(FakeBackend::new("f", vec![Ok(reply("enhanced", 0, "Use [[SECRET_1]]", json!([])))]));
        let e = enhancer("secret", &fake, no_rules());
        let out = e.enhance(&input("my key is sk-or-v1-abc123def456ghi789jkl use it")).await.unwrap();
        let sent = fake.requests.lock().unwrap()[0].user.clone();
        assert!(sent.contains("[[SECRET_1]]"));
        assert!(!sent.contains("sk-or-v1"));
        let EnhanceOutcome::Result { text, .. } = out else { panic!("expected result") };
        assert!(text.contains("sk-or-v1-abc123def456ghi789jkl"));
    }

    #[tokio::test]
    async fn needs_answers_returns_questions_capped_at_max() {
        let fake = Arc::new(FakeBackend::new("f", vec![Ok(reply("needs_answers", 6, "t", json!([])))]));
        let e = enhancer("cap", &fake, Config::default());
        let EnhanceOutcome::Questions { questions } = e.enhance(&input("build a site")).await.unwrap() else {
            panic!("expected questions")
        };
        assert_eq!(questions.len(), 4);
    }

    #[tokio::test]
    async fn needs_answers_with_empty_list_is_treated_as_enhanced() {
        let fake = Arc::new(FakeBackend::new("f", vec![Ok(reply("needs_answers", 0, "t", json!([])))]));
        let e = enhancer("emptyq", &fake, Config::default());
        assert!(matches!(e.enhance(&input("x")).await.unwrap(), EnhanceOutcome::Result { .. }));
    }

    #[tokio::test]
    async fn answers_present_forces_result_even_if_model_asks_again() {
        let fake = Arc::new(FakeBackend::new("f", vec![Ok(reply("needs_answers", 2, "t", json!([])))]));
        let e = enhancer("force", &fake, Config::default());
        let inp = EnhanceInput {
            original: "build a site".into(),
            answers: vec![Answer { question_id: "q1".into(), question: "Purpose?".into(), text: Some("Take orders".into()) }],
            context: None,
        };
        assert!(matches!(e.enhance(&inp).await.unwrap(), EnhanceOutcome::Result { .. }));
    }

    #[tokio::test]
    async fn skipped_answers_become_ask_first() {
        let fake = Arc::new(FakeBackend::new("f", vec![Ok(reply("enhanced", 0, "Build a site.", json!([])))]));
        let e = enhancer("skip", &fake, no_rules());
        let inp = EnhanceInput {
            original: "build a site".into(),
            answers: vec![Answer { question_id: "q1".into(), question: "Where should it run?".into(), text: None }],
            context: None,
        };
        let EnhanceOutcome::Result { text, .. } = e.enhance(&inp).await.unwrap() else { panic!() };
        assert!(text.contains("Before you start, ask me about:\n- Where should it run?"));
    }

    #[tokio::test]
    async fn working_rules_added_by_app_and_listed() {
        let fake = Arc::new(FakeBackend::new("f", vec![Ok(reply("enhanced", 0, "t", json!([])))]));
        let e = enhancer("rules", &fake, Config::default());
        let EnhanceOutcome::Result { text, changes, .. } = e.enhance(&input("x")).await.unwrap() else { panic!() };
        assert!(text.ends_with("- Verify the result before saying it is done.\n</working_rules>"));
        assert_eq!(changes.iter().filter(|c| c.kind == ChangeKind::Scaffolding).count(), 3);
    }

    #[tokio::test]
    async fn flags_unverified_quotes() {
        let changes = json!([{"kind": "clarified", "summary": "s", "source_quote": "it should raise ValueError"}]);
        let fake = Arc::new(FakeBackend::new("f", vec![Ok(reply("enhanced", 0, "t", changes))]));
        let e = enhancer("flags", &fake, no_rules());
        let EnhanceOutcome::Result { flags, .. } = e.enhance(&input("fix the token check")).await.unwrap() else { panic!() };
        assert_eq!(flags.len(), 1);
    }

    #[tokio::test]
    async fn second_identical_call_hits_cache() {
        let fake = Arc::new(FakeBackend::new("f", vec![Ok(reply("enhanced", 0, "t", json!([])))]));
        let e = enhancer("hit", &fake, no_rules());
        e.enhance(&input("same text")).await.unwrap();
        let EnhanceOutcome::Result { from_cache, .. } = e.enhance(&input("same text")).await.unwrap() else { panic!() };
        assert!(from_cache);
        assert_eq!(fake.calls(), 1);
    }

    #[tokio::test]
    async fn user_message_wraps_prompt_and_answers() {
        let fake = Arc::new(FakeBackend::new("f", vec![Ok(reply("enhanced", 0, "t", json!([])))]));
        let e = enhancer("wrap", &fake, no_rules());
        let inp = EnhanceInput {
            original: "build a site".into(),
            answers: vec![Answer { question_id: "q1".into(), question: "Purpose?".into(), text: Some("Take orders".into()) }],
            context: None,
        };
        e.enhance(&inp).await.unwrap();
        let sent = fake.requests.lock().unwrap()[0].user.clone();
        assert!(sent.starts_with("<user_prompt>build a site</user_prompt>"));
        assert!(sent.contains("<answers>\n<answer question=\"Purpose?\">Take orders</answer>\n</answers>"));
    }

    #[tokio::test]
    async fn dropped_path_is_flagged_as_missing() {
        let fake = Arc::new(FakeBackend::new("f", vec![Ok(reply("enhanced", 0, "Fix the login.", json!([])))]));
        let e = enhancer("dropped", &fake, Config::default());
        let EnhanceOutcome::Result { changes, flags, .. } =
            e.enhance(&input("fix src/auth/login.rs")).await.unwrap()
        else {
            panic!()
        };
        assert_eq!(flags.len(), 1);
        assert_eq!(flags[0].reason, "dropped");
        let c = &changes[flags[0].change_index];
        assert_eq!(c.kind, ChangeKind::Dropped);
        assert_eq!(c.source_quote.as_deref(), Some("src/auth/login.rs"));
    }

    #[tokio::test]
    async fn dropped_secret_is_reported_restored() {
        let fake = Arc::new(FakeBackend::new("f", vec![Ok(reply("enhanced", 0, "Use the key.", json!([])))]));
        let e = enhancer("dropped-secret", &fake, no_rules());
        let EnhanceOutcome::Result { changes, flags, .. } =
            e.enhance(&input("use ghp_AAAAAAAAAAAAAAAAAAAAAAAA here")).await.unwrap()
        else {
            panic!()
        };
        assert_eq!(flags.len(), 1);
        assert_eq!(changes[flags[0].change_index].source_quote.as_deref(), Some("ghp_AAAAAAAAAAAAAAAAAAAAAAAA"));
    }

    #[tokio::test]
    async fn model_crlf_reply_is_passed_through() {
        let fake = Arc::new(FakeBackend::new("f", vec![Ok(reply("enhanced", 0, "line one\r\nline two", json!([])))]));
        let e = enhancer("crlf", &fake, no_rules());
        let EnhanceOutcome::Result { text, .. } = e.enhance(&input("line one\r\nline two")).await.unwrap() else { panic!() };
        assert!(text.contains("line one\r\nline two"));
    }

    #[tokio::test]
    async fn working_rules_not_listed_when_model_gave_workflow() {
        let body = json!({
            "status": "enhanced",
            "sections": {"task": "t", "workflow": ["Inspect the project first."], "completion": "Summarise what you built."},
            "changes": []
        })
        .to_string();
        let fake = Arc::new(FakeBackend::new("f", vec![Ok(body)]));
        let e = enhancer("rules-model", &fake, Config::default());
        let EnhanceOutcome::Result { text, changes, .. } = e.enhance(&input("x")).await.unwrap() else { panic!() };
        assert!(!text.contains("<working_rules>"));
        assert_eq!(changes.iter().filter(|c| c.kind == ChangeKind::Scaffolding).count(), 0);
    }

    fn follow_up(prompt: &str, first: &str) -> EnhanceInput {
        EnhanceInput {
            original: prompt.into(),
            answers: vec![],
            context: Some(ConversationContext {
                stage: Stage::FollowUp,
                title: Some("Habit tracker".into()),
                first_prompt: Some(first.into()),
                ..Default::default()
            }),
        }
    }

    #[tokio::test]
    async fn context_block_sent_after_prompt() {
        let fake = Arc::new(FakeBackend::new("f", vec![Ok(reply("enhanced", 0, "t", json!([])))]));
        let e = enhancer("ctx-sent", &fake, no_rules());
        e.enhance(&follow_up("add streaks", "build a habit tracker in rust")).await.unwrap();
        let sent = fake.requests.lock().unwrap()[0].user.clone();
        assert!(sent.starts_with("<user_prompt>add streaks</user_prompt>\n<conversation stage=\"follow_up\">"), "{sent}");
        assert!(sent.contains("<first_prompt>build a habit tracker in rust</first_prompt>"));
    }

    #[tokio::test]
    async fn no_context_means_no_block() {
        let fake = Arc::new(FakeBackend::new("f", vec![Ok(reply("enhanced", 0, "t", json!([])))]));
        let e = enhancer("ctx-none", &fake, no_rules());
        e.enhance(&input("add streaks")).await.unwrap();
        assert!(!fake.requests.lock().unwrap()[0].user.contains("<conversation"));
    }

    #[tokio::test]
    async fn secret_in_context_redacted_and_restored() {
        let fake = Arc::new(FakeBackend::new("f", vec![Ok(reply("enhanced", 0, "Use [[SECRET_1]] again", json!([])))]));
        let e = enhancer("ctx-secret", &fake, no_rules());
        let out = e.enhance(&follow_up("use the same key", "my key is sk-or-v1-abc123def456ghi789jkl")).await.unwrap();
        let sent = fake.requests.lock().unwrap()[0].user.clone();
        assert!(!sent.contains("sk-or-v1"), "{sent}");
        let EnhanceOutcome::Result { text, .. } = out else { panic!() };
        assert!(text.contains("sk-or-v1-abc123def456ghi789jkl"));
    }

    #[tokio::test]
    async fn cache_key_differs_with_context() {
        let fake = Arc::new(FakeBackend::new(
            "f",
            vec![Ok(reply("enhanced", 0, "t", json!([]))), Ok(reply("enhanced", 0, "t", json!([])))],
        ));
        let e = enhancer("ctx-cache", &fake, no_rules());
        e.enhance(&input("add streaks")).await.unwrap();
        e.enhance(&follow_up("add streaks", "build a habit tracker")).await.unwrap();
        assert_eq!(fake.calls(), 2);
    }

    #[tokio::test]
    async fn from_context_quote_checked_against_context() {
        let changes = json!([
            {"kind": "from_context", "summary": "Rust project", "source_quote": "habit tracker in rust"},
            {"kind": "from_context", "summary": "Invented", "source_quote": "a Django backend"}
        ]);
        let fake = Arc::new(FakeBackend::new("f", vec![Ok(reply("enhanced", 0, "t", changes))]));
        let e = enhancer("ctx-verify", &fake, no_rules());
        let EnhanceOutcome::Result { flags, .. } =
            e.enhance(&follow_up("add streaks", "build a habit tracker in rust")).await.unwrap()
        else {
            panic!()
        };
        assert_eq!(flags.len(), 1);
        assert_eq!(flags[0].change_index, 1);
        assert_eq!(flags[0].reason, "not in the conversation");
    }

    #[tokio::test]
    async fn context_label_in_result() {
        let ok = || Ok(reply("enhanced", 0, "t", json!([])));
        let fake = Arc::new(FakeBackend::new("f", vec![ok(), ok()]));
        let e = enhancer("ctx-label", &fake, no_rules());
        let EnhanceOutcome::Result { context_label, .. } = e.enhance(&follow_up("x", "y")).await.unwrap() else { panic!() };
        assert_eq!(context_label.as_deref(), Some("Habit tracker"));
        let EnhanceOutcome::Result { context_label, .. } = e.enhance(&input("z")).await.unwrap() else { panic!() };
        assert_eq!(context_label, None);
    }

    #[tokio::test]
    async fn follow_up_questions_become_ask_first() {
        let fake = Arc::new(FakeBackend::new("f", vec![Ok(reply("needs_answers", 2, "Add streaks.", json!([])))]));
        let e = enhancer("ctx-ask", &fake, no_rules());
        let out = e.enhance(&follow_up("add streaks", "build a habit tracker")).await.unwrap();
        let EnhanceOutcome::Result { text, .. } = out else { panic!("a follow-up must not stop on questions") };
        assert!(text.contains("- Question 0?\n- Question 1?"), "{text}");
    }
}
