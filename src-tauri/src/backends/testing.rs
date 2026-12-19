use super::*;
use std::collections::VecDeque;
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};

pub struct FakeBackend {
    pub name: String,
    pub replies: Mutex<VecDeque<Result<String, BackendError>>>,
    pub calls: AtomicUsize,
    pub requests: Mutex<Vec<EnhanceRequest>>,
}

impl FakeBackend {
    pub fn new(name: &str, replies: Vec<Result<String, BackendError>>) -> Self {
        Self {
            name: name.into(),
            replies: Mutex::new(replies.into()),
            calls: AtomicUsize::new(0),
            requests: Mutex::new(vec![]),
        }
    }

    pub fn calls(&self) -> usize {
        self.calls.load(Ordering::SeqCst)
    }
}

#[async_trait::async_trait]
impl Backend for std::sync::Arc<FakeBackend> {
    fn name(&self) -> &str {
        &self.name
    }

    async fn complete(&self, req: &EnhanceRequest) -> Result<BackendReply, BackendError> {
        self.calls.fetch_add(1, Ordering::SeqCst);
        self.requests.lock().unwrap().push(req.clone());
        let next = self.replies.lock().unwrap().pop_front();
        match next {
            Some(Ok(raw)) => Ok(BackendReply { raw, model: format!("{}-model", self.name), quota: None }),
            Some(Err(e)) => Err(e),
            None => Err(BackendError::Unavailable("no more fake replies".into())),
        }
    }
}
