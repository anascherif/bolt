use crate::contract::{EnhanceResponse, parse_response};
use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

pub const REPAIR_MESSAGE: &str = "Your last reply was not valid JSON. Return only the JSON object.";
const MIN_COOLDOWN: Duration = Duration::from_secs(60);

#[derive(Debug, Clone)]
pub struct EnhanceRequest {
    pub system: Arc<str>,
    pub user: String,
    pub repair: bool,
}

#[derive(Debug, Clone, PartialEq, serde::Serialize)]
pub struct Quota {
    pub remaining: Option<u32>,
    pub limit: Option<u32>,
}

#[derive(Debug, Clone)]
pub struct BackendReply {
    pub raw: String,
    pub model: String,
    pub quota: Option<Quota>,
}

#[derive(Debug, thiserror::Error)]
pub enum BackendError {
    #[error("rate limited")]
    RateLimited { retry_after: Duration },
    #[error("timed out")]
    Timeout,
    #[error("unavailable: {0}")]
    Unavailable(String),
    #[error("http {0}: {1}")]
    Http(u16, String),
    #[error("the saved API key was refused. Open the tray menu, choose Set API keys..., and paste a new key.")]
    KeyRejected,
}

#[async_trait::async_trait]
pub trait Backend: Send + Sync {
    fn name(&self) -> &str;
    async fn complete(&self, req: &EnhanceRequest) -> Result<BackendReply, BackendError>;
}

#[derive(Debug, Clone)]
pub struct ChainSuccess {
    pub response: EnhanceResponse,
    pub backend: String,
    pub model: String,
    pub quota: Option<Quota>,
}

#[derive(Debug, thiserror::Error)]
#[error("all backends failed")]
pub struct ChainError {
    pub attempts: Vec<(String, String)>,
}

pub struct Chain {
    backends: Vec<Box<dyn Backend>>,
    cooldown_until: Mutex<HashMap<String, Instant>>,
}

impl Chain {
    pub fn new(backends: Vec<Box<dyn Backend>>) -> Self {
        Self { backends, cooldown_until: Mutex::new(HashMap::new()) }
    }

    fn cooling_down(&self, name: &str) -> bool {
        self.cooldown_until
            .lock()
            .expect("cooldown lock")
            .get(name)
            .is_some_and(|until| Instant::now() < *until)
    }

    pub async fn run(&self, system: Arc<str>, user: String) -> Result<ChainSuccess, ChainError> {
        let mut attempts = Vec::new();
        for backend in &self.backends {
            let name = backend.name().to_string();
            if self.cooling_down(&name) {
                attempts.push((name, "rate limited, cooling down".into()));
                continue;
            }
            let mut req = EnhanceRequest { system: system.clone(), user: user.clone(), repair: false };
            for _ in 0..2 {
                match backend.complete(&req).await {
                    Ok(reply) => match parse_response(&reply.raw) {
                        Ok(response) => {
                            return Ok(ChainSuccess { response, backend: name, model: reply.model, quota: reply.quota });
                        }
                        Err(_) if !req.repair => req.repair = true,
                        Err(_) => {
                            attempts.push((name.clone(), "bad JSON".into()));
                            break;
                        }
                    },
                    Err(BackendError::RateLimited { retry_after }) => {
                        let wait = retry_after.max(MIN_COOLDOWN);
                        self.cooldown_until.lock().expect("cooldown lock").insert(name.clone(), Instant::now() + wait);
                        attempts.push((name.clone(), format!("rate limited for {}s", wait.as_secs())));
                        break;
                    }
                    Err(e) => {
                        attempts.push((name.clone(), e.to_string()));
                        break;
                    }
                }
            }
        }
        Err(ChainError { attempts })
    }
}

#[cfg(test)]
pub mod testing;

pub mod openai_compat;
pub mod opencode;

#[cfg(test)]
mod tests {
    use super::testing::FakeBackend;
    use super::*;
    use crate::contract::fixtures::GOOD;
    use std::sync::Arc;
    use std::time::Duration;

    fn sys() -> Arc<str> {
        Arc::from("system")
    }

    #[tokio::test]
    async fn first_good_backend_wins() {
        let a = Arc::new(FakeBackend::new("a", vec![Ok(GOOD.into())]));
        let b = Arc::new(FakeBackend::new("b", vec![Ok(GOOD.into())]));
        let chain = Chain::new(vec![Box::new(a.clone()), Box::new(b.clone())]);
        let ok = chain.run(sys(), "u".into()).await.unwrap();
        assert_eq!(ok.backend, "a");
        assert_eq!(b.calls(), 0);
    }

    #[tokio::test]
    async fn rate_limited_falls_through_and_cools_down() {
        let a = Arc::new(FakeBackend::new("a", vec![Err(BackendError::RateLimited { retry_after: Duration::from_secs(60) })]));
        let b = Arc::new(FakeBackend::new("b", vec![Ok(GOOD.into()), Ok(GOOD.into())]));
        let chain = Chain::new(vec![Box::new(a.clone()), Box::new(b.clone())]);
        assert_eq!(chain.run(sys(), "u".into()).await.unwrap().backend, "b");
        assert_eq!(chain.run(sys(), "u".into()).await.unwrap().backend, "b");
        assert_eq!(a.calls(), 1);
    }

    #[tokio::test]
    async fn bad_json_gets_one_repair_then_next() {
        let a = Arc::new(FakeBackend::new("a", vec![Ok("oops".into()), Ok("still oops".into())]));
        let b = Arc::new(FakeBackend::new("b", vec![Ok(GOOD.into())]));
        let chain = Chain::new(vec![Box::new(a.clone()), Box::new(b.clone())]);
        assert_eq!(chain.run(sys(), "u".into()).await.unwrap().backend, "b");
        assert_eq!(a.calls(), 2);
        let reqs = a.requests.lock().unwrap();
        assert!(!reqs[0].repair);
        assert!(reqs[1].repair);
    }

    #[tokio::test]
    async fn repair_success_stays_on_same_backend() {
        let a = Arc::new(FakeBackend::new("a", vec![Ok("oops".into()), Ok(GOOD.into())]));
        let chain = Chain::new(vec![Box::new(a.clone())]);
        assert_eq!(chain.run(sys(), "u".into()).await.unwrap().backend, "a");
    }

    #[tokio::test]
    async fn all_fail_reports_every_attempt() {
        let a = Arc::new(FakeBackend::new("a", vec![Err(BackendError::Timeout)]));
        let b = Arc::new(FakeBackend::new("b", vec![Err(BackendError::Unavailable("x".into()))]));
        let chain = Chain::new(vec![Box::new(a), Box::new(b)]);
        let err = chain.run(sys(), "u".into()).await.unwrap_err();
        assert_eq!(err.attempts.len(), 2);
        assert_eq!(err.attempts[0].0, "a");
        assert_eq!(err.attempts[1].0, "b");
    }
}
