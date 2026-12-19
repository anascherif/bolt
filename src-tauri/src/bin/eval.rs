use prompt_enhancer_lib::app::load_config;
use prompt_enhancer_lib::backends::openai_compat::{groq, openrouter};
use prompt_enhancer_lib::backends::opencode::OpenCodeBackend;
use prompt_enhancer_lib::backends::{Backend, BackendError, BackendReply, Chain, EnhanceRequest};
use prompt_enhancer_lib::cache::ResultCache;
use prompt_enhancer_lib::contract::Answer;
use prompt_enhancer_lib::enhance::{EnhanceError, EnhanceInput, EnhanceOutcome, Enhancer, SYSTEM_PROMPT};
use prompt_enhancer_lib::redact::redact;
use prompt_enhancer_lib::secrets;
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
        None => vec!["groq".into(), "opencode".into()],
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
            let input = EnhanceInput { original: case.text.clone(), answers };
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
                    reasons.push(format!("asked {} questions", questions.len()));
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
            Ok(EnhanceOutcome::Result { text, flags, backend, .. }) => {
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
                let checked = without_ask_first(&text).to_lowercase();
                for f in &case.forbidden {
                    if checked.contains(&f.to_lowercase()) {
                        reasons.push(format!("invented {f:?}"));
                    }
                }
                if !flags.is_empty() {
                    reasons.push(format!("{} flagged quotes", flags.len()));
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
        let ok = reasons.is_empty();
        passed += ok as usize;
        println!(
            "{:<30} {} {:>5.1}s {:<9} {}",
            case.id,
            if ok { "PASS" } else { "FAIL" },
            start.elapsed().as_secs_f32(),
            backend_name,
            reasons.join("; ")
        );
        std::thread::sleep(Duration::from_secs(15));
    }
    println!("total: {passed}/{}", cases.len());
    let _ = std::fs::remove_dir_all(cache_dir);
}
