use bolt_lib::app::load_config;
use bolt_lib::backends::openai_compat::{groq, openrouter};
use bolt_lib::backends::opencode::OpenCodeBackend;
use bolt_lib::backends::{Backend, BackendError, BackendReply, Chain, EnhanceRequest};
use bolt_lib::cache::ResultCache;
use bolt_lib::context::{ConversationContext, Stage};
use bolt_lib::contract::Answer;
use bolt_lib::enhance::{EnhanceError, EnhanceInput, EnhanceOutcome, Enhancer, SYSTEM_PROMPT};
use bolt_lib::redact::redact;
use bolt_lib::secrets;
use serde::Deserialize;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

#[derive(Deserialize)]
struct Case {
    id: String,
    text: String,
    expect: String,
    #[serde(default)]
    must_keep: Vec<String>,
    #[serde(default)]
    must_mention: Vec<String>,
    #[serde(default)]
    forbidden: Vec<String>,
    #[serde(default)]
    context: Option<CaseContext>,
    #[serde(default)]
    must_have_sections: Vec<String>,
    #[serde(default)]
    forbid_sections: Vec<String>,
    #[serde(default)]
    max_chars: Option<usize>,
}

#[derive(Deserialize)]
struct CaseContext {
    title: Option<String>,
    project: Option<String>,
    first_prompt: Option<String>,
    #[serde(default)]
    recent_prompts: Vec<String>,
    last_reply: Option<String>,
}

impl CaseContext {
    fn to_context(&self) -> ConversationContext {
        ConversationContext {
            stage: Stage::FollowUp,
            title: self.title.clone(),
            project: self.project.clone(),
            first_prompt: self.first_prompt.clone(),
            recent_prompts: self.recent_prompts.clone(),
            last_reply: self.last_reply.clone(),
        }
    }
}

struct Spy {
    inner: Box<dyn Backend>,
    seen: Arc<Mutex<Vec<String>>>,
}

#[async_trait::async_trait]
impl Backend for Spy {
    fn name(&self) -> &str {
        self.inner.name()
    }

    async fn complete(&self, req: &EnhanceRequest) -> Result<BackendReply, BackendError> {
        self.seen.lock().unwrap().push(req.user.clone());
        self.inner.complete(req).await
    }
}

fn backend(name: &str, models: (&[String], &[String])) -> Box<dyn Backend> {
    match name {
        "groq" => Box::new(groq(secrets::get_key("groq").expect("no groq key in Credential Manager"), None)),
        "opencode" => Box::new(OpenCodeBackend::new(models.0.to_vec(), Arc::from(SYSTEM_PROMPT))),
        "openrouter" => Box::new(openrouter(
            secrets::get_key("openrouter").expect("no openrouter key in Credential Manager"),
            models.1.to_vec(),
            None,
        )),
        other => panic!("unknown backend {other}"),
    }
}

// The questions the app adds under "ask me about" are allowed to name things the user did not say.
fn without_ask_first(text: &str) -> String {
    let mut out = Vec::new();
    let mut skipping = false;
    for line in text.lines() {
        if line.contains("Before you start, ask me about:") {
            skipping = true;
            continue;
        }
        if skipping && line.starts_with("- ") {
            continue;
        }
        skipping = false;
        out.push(line);
    }
    out.join("\n")
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let pick: Option<Vec<String>> =
        args.iter().position(|a| a == "--only").and_then(|i| args.get(i + 1)).map(|s| s.split(',').map(String::from).collect());
    let only = args.iter().position(|a| a == "--backend").and_then(|i| args.get(i + 1)).cloned();
    let (config, _) = load_config();
    secrets::import_groq_from_env();
    let names: Vec<String> = match &only {
        Some(n) => vec![n.clone()],
        None => vec!["groq".into()],
    };
    let seen = Arc::new(Mutex::new(Vec::new()));
    let backends: Vec<Box<dyn Backend>> = names
        .iter()
        .map(|n| {
            Box::new(Spy {
                inner: backend(n, (&config.opencode_models, &config.openrouter_models)),
                seen: seen.clone(),
            }) as Box<dyn Backend>
        })
        .collect();
    let cache_dir = std::env::temp_dir().join(format!("pe-eval-{}", std::process::id()));
    let enhancer = Enhancer::new(Chain::new(backends), ResultCache::load(cache_dir.join("cache.json"), 1), config);

    let cases: Vec<Case> =
        serde_json::from_str(include_str!("../../../prompts/eval/cases.json")).expect("cases.json parses");
    let mut passed = 0;
    let cases: Vec<&Case> = cases.iter().filter(|c| pick.as_ref().is_none_or(|p| p.contains(&c.id))).collect();
    let log_dir = std::env::temp_dir().join("pe-eval-out");
    let _ = std::fs::create_dir_all(&log_dir);
    for case in cases.iter().copied() {
        seen.lock().unwrap().clear();
        let start = Instant::now();
        let mut reasons = Vec::new();
        // Groq's free tier allows about 8,000 tokens a minute: on a rate limit, wait out the cooldown once.
        let run = |answers: Vec<Answer>| {
            let context = case.context.as_ref().map(CaseContext::to_context);
            let input = EnhanceInput { original: case.text.clone(), answers, context };
            match tauri::async_runtime::block_on(enhancer.enhance(&input)) {
                Err(EnhanceError::AllFailed(_)) => {
                    std::thread::sleep(Duration::from_secs(65));
                    tauri::async_runtime::block_on(enhancer.enhance(&input))
                }
                other => other,
            }
        };
        let first = run(vec![]);
        let final_outcome = match first {
            Ok(EnhanceOutcome::Questions { questions }) => {
                if case.expect != "questions" {
                    let asked: Vec<&str> = questions.iter().map(|q| q.text.as_str()).collect();
                    reasons.push(format!("asked {asked:?}"));
                }
                let skipped = questions
                    .iter()
                    .map(|q| Answer { question_id: q.id.clone(), question: q.text.clone(), text: None })
                    .collect();
                run(skipped)
            }
            Ok(r) => {
                if case.expect == "questions" {
                    reasons.push("no questions".into());
                }
                Ok(r)
            }
            Err(e) => Err(e),
        };
        let backend_name = match final_outcome {
            Ok(EnhanceOutcome::Result { text, changes, flags, backend, .. }) => {
                let _ = std::fs::write(log_dir.join(format!("{}.txt", case.id)), &text);
                for k in &case.must_keep {
                    if !text.contains(k.as_str()) {
                        reasons.push(format!("lost {k:?}"));
                    }
                    if redact(k).count() > 0 && seen.lock().unwrap().iter().any(|u| u.contains(k.as_str())) {
                        reasons.push(format!("secret {k:?} was sent"));
                    }
                }
                for m in &case.must_mention {
                    if !text.to_lowercase().contains(&m.to_lowercase()) {
                        reasons.push(format!("lost {m:?}"));
                    }
                }
                // Contrast is a quality standard, not a colour choice.
                let checked = without_ask_first(&text).to_lowercase().replace("color contrast", "").replace("colour contrast", "").replace("accessible colo", "");
                for f in &case.forbidden {
                    if checked.contains(&f.to_lowercase()) {
                        reasons.push(format!("invented {f:?}"));
                    }
                }
                for f in &flags {
                    let quote = changes.get(f.change_index).and_then(|c| c.source_quote.as_deref()).unwrap_or("");
                    reasons.push(format!("flagged {quote:?} ({})", f.reason));
                }
                for s in &case.must_have_sections {
                    if !text.contains(&format!("<{s}>")) {
                        reasons.push(format!("no <{s}>"));
                    }
                }
                for s in &case.forbid_sections {
                    if text.contains(&format!("<{s}>")) {
                        reasons.push(format!("has <{s}>"));
                    }
                }
                if let Some(max) = case.max_chars.filter(|m| text.chars().count() > *m) {
                    reasons.push(format!("{} chars, over {max}", text.chars().count()));
                }
                backend
            }
            Ok(EnhanceOutcome::Questions { .. }) => {
                reasons.push("asked again after answers".into());
                String::new()
            }
            Err(EnhanceError::AllFailed(c)) => {
                reasons.push(format!("error: {:?}", c.attempts));
                String::new()
            }
            Err(e) => {
                reasons.push(format!("error: {e}"));
                String::new()
            }
        };
        // About 4 characters per token for English: an estimate, not Groq's count.
        let sent: usize = seen.lock().unwrap().iter().map(|u| u.chars().count() + SYSTEM_PROMPT.chars().count()).sum();
        let ok = reasons.is_empty();
        passed += ok as usize;
        println!(
            "{:<30} {} {:>5.1}s {:<9} ~{:>5} tok in  {}",
            case.id,
            if ok { "PASS" } else { "FAIL" },
            start.elapsed().as_secs_f32(),
            backend_name,
            sent / 4,
            reasons.join("; ")
        );
        std::thread::sleep(Duration::from_secs(15));
    }
    println!("total: {passed}/{}", cases.len());
    let _ = std::fs::remove_dir_all(cache_dir);
}
