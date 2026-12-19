use super::{Backend, BackendError, BackendReply, EnhanceRequest, REPAIR_MESSAGE};
use regex::Regex;
use serde_json::json;
use std::path::{Path, PathBuf};
use std::sync::{Arc, LazyLock};
use std::os::windows::process::CommandExt;
use std::time::Duration;

const TIMEOUT: Duration = Duration::from_secs(45);
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

static ANSI: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\x1b\[[0-9;?]*[A-Za-z]").expect("valid ansi pattern"));

pub fn find_opencode() -> Option<PathBuf> {
    let npm_exe = dirs::data_dir()?.join(r"npm\node_modules\opencode-ai\bin\opencode.exe");
    if npm_exe.is_file() {
        return Some(npm_exe);
    }
    std::env::var_os("PATH")?
        .to_string_lossy()
        .split(';')
        .map(|dir| Path::new(dir).join("opencode.exe"))
        .find(|p| p.is_file())
}

pub fn clean_output(stdout: &str) -> Option<String> {
    let text = ANSI.replace_all(stdout, "").trim().to_string();
    (!text.is_empty()).then_some(text)
}

pub fn agent_config(system: &str) -> String {
    let tools: serde_json::Map<String, serde_json::Value> = [
        "*", "bash", "edit", "write", "read", "grep", "glob", "list", "patch", "webfetch", "websearch",
        "todowrite", "todoread", "task", "skill", "question",
    ]
    .iter()
    .map(|t| (t.to_string(), json!(false)))
    .collect();
    let cfg = json!({
        "$schema": "https://opencode.ai/config.json",
        "agent": {"enhancer": {
            "mode": "primary",
            "description": "Rewrites prompts without adding anything",
            "prompt": system,
            "tools": tools,
            "permission": {"edit": "deny", "bash": "deny", "webfetch": "deny"}
        }}
    });
    serde_json::to_string_pretty(&cfg).expect("config serialises")
}

pub struct OpenCodeBackend {
    binary: Option<PathBuf>,
    models: Vec<String>,
    system: Arc<str>,
    sandbox: PathBuf,
}

impl OpenCodeBackend {
    pub fn new(models: Vec<String>, system: Arc<str>) -> Self {
        Self::with_binary(find_opencode(), models, system)
    }

    pub fn with_binary(binary: Option<PathBuf>, models: Vec<String>, system: Arc<str>) -> Self {
        Self { binary, models, system, sandbox: crate::config::config_dir().join("sandbox") }
    }

    fn prepare_sandbox(&self) -> std::io::Result<PathBuf> {
        let work = self.sandbox.join("work");
        std::fs::create_dir_all(&work)?;
        std::fs::write(work.join("opencode.json"), agent_config(&self.system))?;
        Ok(work)
    }

    async fn run_once(&self, binary: &Path, work: &Path, model: &str, message: &str) -> Result<String, BackendError> {
        // Separate data/config/home folders keep enhancer sessions out of the user's own
        // OpenCode history and stop OpenCode from loading the user's skills into the prompt.
        let mut cmd = tokio::process::Command::new(binary);
        cmd.args(["run", "--pure", "--agent", "enhancer", "-m", &format!("opencode/{model}"), message])
            .current_dir(work)
            .env("XDG_DATA_HOME", self.sandbox.join("data"))
            .env("XDG_CONFIG_HOME", self.sandbox.join("config"))
            .env("XDG_CACHE_HOME", self.sandbox.join("cache"))
            .env("XDG_STATE_HOME", self.sandbox.join("state"))
            .env("USERPROFILE", self.sandbox.join("home"))
            .env("HOME", self.sandbox.join("home"))
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::piped())
            .creation_flags(CREATE_NO_WINDOW)
            .kill_on_drop(true);
        let child = cmd.spawn().map_err(|e| BackendError::Unavailable(e.to_string()))?;
        let pid = child.id();
        match tokio::time::timeout(TIMEOUT, child.wait_with_output()).await {
            Ok(Ok(out)) if out.status.success() => clean_output(&String::from_utf8_lossy(&out.stdout))
                .ok_or_else(|| BackendError::Unavailable("empty reply".into())),
            Ok(Ok(out)) => {
                let stderr = clean_output(&String::from_utf8_lossy(&out.stderr)).unwrap_or_default();
                let tail: String = stderr.chars().rev().take(300).collect::<Vec<_>>().into_iter().rev().collect();
                Err(BackendError::Unavailable(format!("opencode exited with {}: {tail}", out.status)))
            }
            Ok(Err(e)) => Err(BackendError::Unavailable(e.to_string())),
            Err(_) => {
                if let Some(pid) = pid {
                    let _ = std::process::Command::new("taskkill")
                        .args(["/PID", &pid.to_string(), "/T", "/F"])
                        .creation_flags(CREATE_NO_WINDOW)
                        .output();
                }
                Err(BackendError::Timeout)
            }
        }
    }
}

#[async_trait::async_trait]
impl Backend for OpenCodeBackend {
    fn name(&self) -> &str {
        "opencode"
    }

    async fn complete(&self, req: &EnhanceRequest) -> Result<BackendReply, BackendError> {
        let Some(binary) = &self.binary else {
            return Err(BackendError::Unavailable("opencode not installed (npm i -g opencode-ai)".into()));
        };
        let work = self.prepare_sandbox().map_err(|e| BackendError::Unavailable(e.to_string()))?;
        let message = if req.repair { format!("{}\n\n{}", req.user, REPAIR_MESSAGE) } else { req.user.clone() };
        let mut last = BackendError::Unavailable("no models configured".into());
        for model in &self.models {
            match self.run_once(binary, &work, model, &message).await {
                Ok(raw) => return Ok(BackendReply { raw, model: model.clone(), quota: None }),
                Err(e) => last = e,
            }
        }
        Err(last)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn real_stdout_is_the_answer() {
        let raw = include_str!("../../tests/fixtures/opencode_run_pong.txt");
        assert_eq!(clean_output(raw), Some("pong".to_string()));
    }

    #[test]
    fn ansi_codes_are_stripped() {
        let raw = "\u{1b}[0m{\"status\":\"enhanced\"}\u{1b}[0m\r\n";
        assert_eq!(clean_output(raw), Some("{\"status\":\"enhanced\"}".to_string()));
    }

    #[test]
    fn blank_output_is_none() {
        assert_eq!(clean_output("\u{1b}[0m\r\n  \n"), None);
    }

    #[test]
    fn agent_config_disables_every_tool_and_embeds_prompt() {
        let cfg: serde_json::Value = serde_json::from_str(&agent_config("SYSTEM PROMPT")).unwrap();
        let agent = &cfg["agent"]["enhancer"];
        assert_eq!(agent["prompt"], "SYSTEM PROMPT");
        assert_eq!(agent["mode"], "primary");
        for tool in ["*", "bash", "edit", "write", "read", "webfetch"] {
            assert_eq!(agent["tools"][tool], false, "{tool} must be disabled");
        }
        assert_eq!(agent["permission"]["bash"], "deny");
    }

    #[tokio::test]
    async fn missing_binary_is_unavailable() {
        let b = OpenCodeBackend::with_binary(None, vec!["big-pickle".into()], Arc::from("s"));
        let req = EnhanceRequest { system: Arc::from("s"), user: "u".into(), repair: false };
        assert!(matches!(b.complete(&req).await, Err(BackendError::Unavailable(_))));
    }

    #[tokio::test]
    #[ignore]
    async fn live_opencode_smoke() {
        let system: Arc<str> = Arc::from(include_str!("../../../spike/enhancer_prompt.md"));
        let b = OpenCodeBackend::new(crate::config::Config::default().opencode_models, system.clone());
        let req = EnhanceRequest {
            system,
            user: "<user_prompt>fix the bug in src/auth/login.rs where the token expire check use < instead of <=</user_prompt>".into(),
            repair: false,
        };
        let reply = b.complete(&req).await.unwrap();
        assert!(crate::contract::parse_response(&reply.raw).is_ok(), "raw: {}", reply.raw);
    }
}
