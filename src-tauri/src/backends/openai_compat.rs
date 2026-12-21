use super::{Backend, BackendError, BackendReply, EnhanceRequest, Quota, REPAIR_MESSAGE};
use serde_json::{Value, json};
use std::time::Duration;

const TIMEOUT: Duration = Duration::from_secs(15);
const BASE_OUTPUT_TOKENS: u32 = 1500;
const MAX_OUTPUT_TOKENS: u32 = 16_384;
const DEFAULT_RETRY_AFTER: Duration = Duration::from_secs(60);

enum Flavor {
    Groq,
    OpenRouter { models: Vec<String> },
}

pub struct OpenAiCompat {
    name: &'static str,
    base_url: String,
    api_key: String,
    flavor: Flavor,
    client: reqwest::Client,
}

fn client() -> reqwest::Client {
    reqwest::Client::builder()
        .timeout(TIMEOUT)
        .user_agent("bolt")
        .build()
        .expect("http client builds")
}

pub fn groq(api_key: String, base_url: Option<String>) -> OpenAiCompat {
    OpenAiCompat {
        name: "groq",
        base_url: base_url.unwrap_or_else(|| "https://api.groq.com/openai/v1".into()),
        api_key,
        flavor: Flavor::Groq,
        client: client(),
    }
}

pub fn openrouter(api_key: String, models: Vec<String>, base_url: Option<String>) -> OpenAiCompat {
    let mut models = models;
    models.retain(|m| m != "openrouter/free");
    models.push("openrouter/free".into());
    OpenAiCompat {
        name: "openrouter",
        base_url: base_url.unwrap_or_else(|| "https://openrouter.ai/api/v1".into()),
        api_key,
        flavor: Flavor::OpenRouter { models },
        client: client(),
    }
}

impl OpenAiCompat {
    fn body(&self, req: &EnhanceRequest) -> Value {
        let mut messages = vec![];
        match &self.flavor {
            Flavor::Groq => messages.push(json!({"role": "system", "content": &*req.system})),
            Flavor::OpenRouter { .. } => messages.push(json!({
                "role": "system",
                "content": [{"type": "text", "text": &*req.system, "cache_control": {"type": "ephemeral"}}]
            })),
        }
        messages.push(json!({"role": "user", "content": req.user}));
        if req.repair {
            messages.push(json!({"role": "user", "content": REPAIR_MESSAGE}));
        }
        let budget = output_budget(&req.user);
        match &self.flavor {
            Flavor::Groq => json!({
                "model": "openai/gpt-oss-120b",
                "messages": messages,
                "response_format": {"type": "json_object"},
                "temperature": 0.2,
                "reasoning_effort": "medium",
                "max_completion_tokens": budget,
            }),
            Flavor::OpenRouter { models } => json!({
                "model": models[0],
                "models": models,
                "messages": messages,
                "response_format": {"type": "json_object"},
                "temperature": 0.2,
                "max_tokens": budget,
            }),
        }
    }
}

// The reply repeats the whole rewritten prompt, and gpt-oss counts its reasoning against the same limit:
// a 9,078-character prompt measured 2,586 completion tokens. One token per character leaves room for
// scripts that need more tokens per character; Groq charges used tokens, not the limit.
fn output_budget(user: &str) -> u32 {
    let chars = u32::try_from(user.chars().count()).unwrap_or(u32::MAX);
    BASE_OUTPUT_TOKENS.saturating_add(chars).min(MAX_OUTPUT_TOKENS)
}

fn header_u32(h: &reqwest::header::HeaderMap, name: &str) -> Option<u32> {
    h.get(name)?.to_str().ok()?.trim().parse().ok()
}

fn map_send_error(e: reqwest::Error) -> BackendError {
    if e.is_timeout() { BackendError::Timeout } else { BackendError::Unavailable(e.to_string()) }
}

#[async_trait::async_trait]
impl Backend for OpenAiCompat {
    fn name(&self) -> &str {
        self.name
    }

    async fn complete(&self, req: &EnhanceRequest) -> Result<BackendReply, BackendError> {
        let resp = self
            .client
            .post(format!("{}/chat/completions", self.base_url))
            .bearer_auth(&self.api_key)
            .json(&self.body(req))
            .send()
            .await
            .map_err(map_send_error)?;
        let status = resp.status();
        let headers = resp.headers().clone();
        if status.as_u16() == 429 {
            let secs = header_u32(&headers, "retry-after").map(|s| Duration::from_secs(s as u64));
            return Err(BackendError::RateLimited { retry_after: secs.unwrap_or(DEFAULT_RETRY_AFTER) });
        }
        if status.as_u16() == 401 {
            return Err(BackendError::KeyRejected);
        }
        if status.is_server_error() {
            return Err(BackendError::Unavailable(format!("server error {status}")));
        }
        if !status.is_success() {
            let text = resp.text().await.unwrap_or_default();
            return Err(BackendError::Http(status.as_u16(), text.chars().take(300).collect()));
        }
        let body: Value = resp.json().await.map_err(map_send_error)?;
        let raw = body["choices"][0]["message"]["content"].as_str().unwrap_or("").to_string();
        if raw.trim().is_empty() {
            return Err(BackendError::Unavailable("empty reply".into()));
        }
        let quota = match (
            header_u32(&headers, "x-ratelimit-remaining-requests"),
            header_u32(&headers, "x-ratelimit-limit-requests"),
        ) {
            (None, None) => None,
            (remaining, limit) => Some(Quota { remaining, limit }),
        };
        Ok(BackendReply { raw, model: body["model"].as_str().unwrap_or("").to_string(), quota })
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use super::*;
    use serde_json::json;
    use wiremock::matchers::{body_partial_json, header, method, path};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    fn req(repair: bool) -> EnhanceRequest {
        EnhanceRequest { system: Arc::from("SYSTEM"), user: "<user_prompt>x</user_prompt>".into(), repair }
    }

    fn ok_body() -> serde_json::Value {
        json!({"model": "openai/gpt-oss-120b", "choices": [{"message": {"content": "{}"}}]})
    }

    #[test]
    fn output_budget_grows_with_the_prompt() {
        assert_eq!(output_budget(&"a".repeat(9000)), 10_500);
        assert_eq!(output_budget("short"), 1505);
        assert_eq!(output_budget(&"é".repeat(100_000)), 16_384);
    }

    #[tokio::test]
    async fn long_prompt_asks_for_a_larger_output_limit() {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .and(body_partial_json(json!({"max_completion_tokens": 10_500 + 27})))
            .respond_with(ResponseTemplate::new(200).set_body_json(ok_body()))
            .mount(&server)
            .await;
        let b = groq("k".into(), Some(server.uri()));
        let r = EnhanceRequest { system: Arc::from("SYSTEM"), user: format!("<user_prompt>{}</user_prompt>", "a".repeat(9000)), repair: false };
        assert!(b.complete(&r).await.is_ok());
    }

    #[tokio::test]
    async fn groq_sends_expected_body_and_reads_content() {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path("/chat/completions"))
            .and(header("authorization", "Bearer k"))
            .and(body_partial_json(json!({"model": "openai/gpt-oss-120b", "reasoning_effort": "medium", "response_format": {"type": "json_object"}})))
            .respond_with(
                ResponseTemplate::new(200)
                    .set_body_json(ok_body())
                    .insert_header("x-ratelimit-remaining-requests", "997")
                    .insert_header("x-ratelimit-limit-requests", "1000"),
            )
            .mount(&server)
            .await;
        let b = groq("k".into(), Some(server.uri()));
        let reply = b.complete(&req(false)).await.unwrap();
        assert_eq!(reply.raw, "{}");
        assert_eq!(reply.model, "openai/gpt-oss-120b");
        assert_eq!(reply.quota, Some(Quota { remaining: Some(997), limit: Some(1000) }));
    }

    #[tokio::test]
    async fn groq_429_maps_to_rate_limited() {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .respond_with(ResponseTemplate::new(429).insert_header("retry-after", "120"))
            .mount(&server)
            .await;
        let err = groq("k".into(), Some(server.uri())).complete(&req(false)).await.unwrap_err();
        assert!(matches!(err, BackendError::RateLimited { retry_after } if retry_after == Duration::from_secs(120)));
    }

    #[tokio::test]
    async fn refused_key_maps_to_key_rejected() {
        let server = MockServer::start().await;
        let body = json!({"error": {"message": "Invalid API Key", "type": "invalid_request_error", "code": "invalid_api_key"}});
        Mock::given(method("POST")).respond_with(ResponseTemplate::new(401).set_body_json(body)).mount(&server).await;
        let err = groq("k".into(), Some(server.uri())).complete(&req(false)).await.unwrap_err();
        assert!(matches!(err, BackendError::KeyRejected), "{err:?}");
    }

    #[test]
    fn key_rejected_says_where_to_replace_the_key() {
        let msg = BackendError::KeyRejected.to_string();
        assert!(msg.contains("Set API keys"), "{msg}");
        assert!(!msg.contains('{'), "{msg}");
    }

    #[tokio::test]
    async fn server_error_maps_to_unavailable() {
        let server = MockServer::start().await;
        Mock::given(method("POST")).respond_with(ResponseTemplate::new(503)).mount(&server).await;
        let err = groq("k".into(), Some(server.uri())).complete(&req(false)).await.unwrap_err();
        assert!(matches!(err, BackendError::Unavailable(_)));
    }

    #[tokio::test]
    async fn repair_appends_second_user_message() {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .and(body_partial_json(json!({"messages": [{}, {}, {"role": "user", "content": REPAIR_MESSAGE}]})))
            .respond_with(ResponseTemplate::new(200).set_body_json(ok_body()))
            .mount(&server)
            .await;
        assert!(groq("k".into(), Some(server.uri())).complete(&req(true)).await.is_ok());
    }

    #[tokio::test]
    async fn openrouter_sends_models_array_ending_with_router() {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .and(body_partial_json(json!({
                "models": ["x/y:free", "openrouter/free"],
                "messages": [{"role": "system", "content": [{"type": "text", "cache_control": {"type": "ephemeral"}}]}]
            })))
            .respond_with(ResponseTemplate::new(200).set_body_json(ok_body()))
            .mount(&server)
            .await;
        let b = openrouter("k".into(), vec!["x/y:free".into()], Some(server.uri()));
        assert!(b.complete(&req(false)).await.is_ok());
    }

    #[tokio::test]
    #[ignore]
    async fn live_groq_smoke() {
        let key = crate::secrets::get_key("groq").or_else(|| std::env::var("GROQ_API_KEY").ok()).expect("groq key");
        let b = groq(key, None);
        let r = EnhanceRequest {
            system: Arc::from(include_str!("../../../spike/enhancer_prompt.md")),
            user: "<user_prompt>fix the bug in src/auth/login.rs where the token expire check use < instead of <= , dont touch the other files and run cargo test after</user_prompt>".into(),
            repair: false,
        };
        let reply = b.complete(&r).await.unwrap();
        assert!(crate::contract::parse_response(&reply.raw).is_ok(), "raw: {}", reply.raw);
    }
}
