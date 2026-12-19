# Prompt Enhancer Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** A Windows tray app that, on a global hotkey, takes the prompt the user is typing, gets a structured no-invention rewrite from a free LLM backend chain, and shows it in a popup with Keep / Discard.

**Architecture:** Tauri 2 app. A pure-Rust core (redaction, response contract, renderer, cache, backend chain, enhance pipeline) is fully unit-tested and knows nothing about Windows or the UI. A thin Windows layer (hotkey, clipboard capture, paste-back, tray) and a plain HTML popup sit on top. Backends: Groq `openai/gpt-oss-120b` first, a hidden local `opencode serve` second, optional OpenRouter `:free` third.

**Tech Stack:** Rust (MSVC toolchain), Tauri 2, `tauri-plugin-global-shortcut`, `tauri-plugin-autostart`, `reqwest` (rustls), `serde`/`serde_json`/`toml`, `async-trait`, `regex`, `sha2`, `arboard`, `windows` crate, `keyring`, `thiserror`, `dirs`; tests with `tokio` and `wiremock`. Popup in plain HTML/CSS/JS (no framework).

**Spec:** `docs/specs/2026-12-19-prompt-enhancer-design.md`

## Global Constraints

- Repo root: `C:\Users\DELL 5420\Desktop\prompt-enhancer`. Rust crate in `src-tauri/`, popup in `ui/`, prompts in `prompts/`.
- Commit messages: no `Co-Authored-By`, no mention of AI, Claude or Anthropic. Commits are local only; do not push.
- Docs and README: no emojis. Code comments only for a non-obvious "why".
- Default hotkey `Ctrl+Shift+Space`, configurable.
- Groq: `POST https://api.groq.com/openai/v1/chat/completions`, model `openai/gpt-oss-120b`, `reasoning_effort: "low"`, `response_format: {"type": "json_object"}`, `temperature: 0.2`, max output 1,500 tokens, timeout 15 s.
- OpenCode: drive the user's installed `opencode` CLI/server only, never OpenCode's HTTP inference API. Default models in order: `big-pickle`, `deepseek-v4.1-flash-free`. Timeout 45 s.
- OpenRouter: optional, off until a key is set; only model IDs ending in `:free`, max 3, plus `openrouter/free`; max output 1,500 tokens; timeout 15 s.
- Secrets are redacted before any text leaves the machine and restored only in the final text the user keeps.
- The user's original text is never modified until they press Keep. Every failure path (error, timeout, quota, bad JSON) leaves it untouched.
- Max questions per prompt: 4 (configurable). Output format default: XML tags; alternative: Markdown headings.
- Max input length: 12,000 characters (my call: keeps one request well under any free tier's per-request limits).
- API keys live in Windows Credential Manager (service `prompt-enhancer`, users `groq`, `openrouter`), never in a file.
- Config file: `%APPDATA%\prompt-enhancer\config.toml`. Cache file: `%APPDATA%\prompt-enhancer\cache.json`. OpenCode sandbox: `%APPDATA%\prompt-enhancer\sandbox\`.

## Review Focus

1. The hotkey's own modifiers (Ctrl, Shift) are still held when the app sends Ctrl+A / Ctrl+C, which turns them into Ctrl+Shift+A / Ctrl+Shift+C: capture must wait for modifiers to be released. Test in Task 11.
2. The target window is closed or changes between the hotkey and Keep: paste must not land in another window; the text goes to the clipboard and the popup says so. Test in Task 11.
3. The user's clipboard held something before the hotkey: it must be restored after capture and after paste, text or image. Test in Task 11.
4. The hotkey is pressed again while a request is running or the popup is open: the second press is ignored. Test in Task 11.
5. Non-English text, emoji, CRLF line endings and over-long input: redaction and restore must work on character boundaries, CRLF must survive, input over 12,000 characters is rejected before any request. Tests in Tasks 2 and 10.

---

### Task 1: Toolchain and Tauri skeleton

**Files:**
- Create: `.gitignore`, `rust-toolchain.toml`, `src-tauri/` (from `cargo tauri init`), `ui/index.html`
- Modify: `src-tauri/Cargo.toml`, `src-tauri/tauri.conf.json`

**Interfaces:**
- Produces: a crate named `prompt_enhancer` (lib) with `src-tauri/src/lib.rs` exposing `pub fn run()` and declaring the modules later tasks add; binary `src-tauri/src/main.rs` calling `prompt_enhancer::run()`.

- [ ] **Step 1: Install the Microsoft C++ build tools** (about 6 GB; 25 GB free on C:)

Run: `winget install --id Microsoft.VisualStudio.2022.BuildTools -e --override "--quiet --wait --add Microsoft.VisualStudio.Workload.VCTools --includeRecommended"`
Expected: `Successfully installed`.

- [ ] **Step 2: Pin the project to the MSVC toolchain without changing the user's global default (GNU)**

Create `rust-toolchain.toml`:
```toml
[toolchain]
channel = "stable-x86_64-pc-windows-msvc"
```
Run in the repo root: `rustc -vV`
Expected: `host: x86_64-pc-windows-msvc`. If rustup rejects the channel string, delete the file and run `rustup override set stable-x86_64-pc-windows-msvc` in the repo root instead.

- [ ] **Step 3: Install the Tauri CLI**

Run: `cargo install tauri-cli --version "^2" --locked`
Expected: `cargo tauri --version` prints `tauri-cli 2.x`.

- [ ] **Step 4: git init and ignore build output**

`git init`, then `.gitignore` containing `target/`, `src-tauri/target/`, `spike/results/`, `node_modules/`, `*.log`. Commit the existing `docs/` and `spike/` (code only, not results).

- [ ] **Step 5: Scaffold Tauri**

Run `cargo tauri init` in the repo root with: app name `prompt-enhancer`, window title `Prompt Enhancer`, frontend dist `../ui`, no dev server URL, no frontend dev/build commands. Create `ui/index.html` with a placeholder `<div id="app">Prompt Enhancer</div>`.
In `tauri.conf.json`: identifier `com.local.promptenhancer`; one window labelled `popup`, `visible: false`, `decorations: false`, `alwaysOnTop: true`, `skipTaskbar: true`, `width: 560`, `height: 520`, `resizable: true`.
Add to `src-tauri/Cargo.toml` all dependencies from the Tech Stack line (`tauri` with feature `tray-icon`; `reqwest` with `json`, `rustls-tls`, default features off; `keyring` with `windows-native`; `windows` with features `Win32_Foundation`, `Win32_UI_Input_KeyboardAndMouse`, `Win32_UI_WindowsAndMessaging`, `Win32_System_DataExchange`, `Win32_System_Threading`, `Win32_System_ProcessStatus`), dev-deps `tokio` (`macros`, `rt-multi-thread`) and `wiremock`.

- [ ] **Step 6: Build**

Run: `cd src-tauri && cargo build`
Expected: builds with no errors.

- [ ] **Step 7: Commit**

```bash
git add -A
git commit -m "chore: tauri 2 skeleton on msvc toolchain"
```

---

### Task 2: Secret redaction

**Files:**
- Create: `src-tauri/src/redact.rs`
- Modify: `src-tauri/src/lib.rs` (add `pub mod redact;`)

**Interfaces:**
- Produces:
  - `pub struct Redacted { pub text: String, secrets: Vec<String> }`
  - `pub fn redact(input: &str) -> Redacted`
  - `impl Redacted { pub fn restore(&self, s: &str) -> String; pub fn count(&self) -> usize }`
  - Placeholders are exactly `[[SECRET_1]]`, `[[SECRET_2]]`, … numbered by first appearance; the same secret twice gets the same number.

- [ ] **Step 1: Write the failing tests** (in `redact.rs` `#[cfg(test)] mod tests`)

```rust
#[test] fn redacts_openrouter_key() {
    let r = redact("my key is sk-or-v1-abc123def456ghi789jkl , use it");
    assert_eq!(r.text, "my key is [[SECRET_1]] , use it");
    assert_eq!(r.count(), 1);
}
#[test] fn same_secret_same_placeholder() {
    let r = redact("a ghp_AAAAAAAAAAAAAAAAAAAAAAAA b ghp_AAAAAAAAAAAAAAAAAAAAAAAA");
    assert_eq!(r.text, "a [[SECRET_1]] b [[SECRET_1]]");
}
#[test] fn redacts_value_of_password_pair_only() {
    let r = redact("db password=hunter2xyz ok");
    assert_eq!(r.text, "db password=[[SECRET_1]] ok");
}
#[test] fn round_trip_restores() {
    let src = "key gsk_ABCDEFGHIJKLMNOPQRSTUVWX1234 and AKIAABCDEFGHIJKLMNOP";
    let r = redact(src);
    assert!(!r.text.contains("gsk_"));
    assert_eq!(r.restore(&r.text), src);
}
#[test] fn multibyte_and_crlf_survive() {
    let src = "café 🚀\r\ntoken: sk-ant-api03-ZZZZZZZZZZZZZZZZZZZZ\r\nfin";
    let r = redact(src);
    assert_eq!(r.text, "café 🚀\r\ntoken: [[SECRET_1]]\r\nfin");
    assert_eq!(r.restore(&r.text), src);
}
#[test] fn nothing_to_redact_is_identity() {
    let r = redact("fix src/auth/login.rs where < should be <=");
    assert_eq!(r.text, "fix src/auth/login.rs where < should be <=");
    assert_eq!(r.count(), 0);
}
#[test] fn redacts_pem_block() {
    let src = "-----BEGIN RSA PRIVATE KEY-----\nMIIEow\n-----END RSA PRIVATE KEY-----";
    assert_eq!(redact(src).text, "[[SECRET_1]]");
}
```

- [ ] **Step 2: Run to verify failure**

Run: `cd src-tauri && cargo test redact`
Expected: FAIL (`redact` not defined).

- [ ] **Step 3: Implement `redact` and `Redacted::restore`**

Patterns (compile once with `std::sync::LazyLock<Regex>`), tried in this order: PEM private key blocks; `sk-[A-Za-z0-9_-]{16,}`; `gsk_[A-Za-z0-9]{20,}`; `gh[pousr]_[A-Za-z0-9]{20,}`; `github_pat_[A-Za-z0-9_]{20,}`; `AKIA[0-9A-Z]{16}`; JWT `eyJ[\w-]+\.[\w-]+\.[\w-]+`; and `(?i)\b(password|passwd|pwd|token|secret|api[_-]?key)\s*[:=]\s*(\S+)` where only group 2 is replaced. Do the replacement on `&str` slices from regex match offsets (always char boundaries), never by byte arithmetic of your own.

- [ ] **Step 4: Run tests**

Run: `cargo test redact`
Expected: 7 passed.

- [ ] **Step 5: Commit** — `git commit -am "feat: redact secrets before sending"` (add the new file first).

---

### Task 3: Response contract and source check

**Files:**
- Create: `src-tauri/src/contract.rs`
- Modify: `src-tauri/src/lib.rs` (add `pub mod contract;`)

**Interfaces:**
- Produces (all `#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]`):
  - `pub enum Status { NeedsAnswers, Enhanced }` (serde `snake_case`)
  - `pub struct Question { pub id: String, pub text: String, #[serde(default)] pub why: String }`
  - `pub struct Sections { pub task: String, pub context: Option<String>, #[serde(default)] pub requirements: Vec<String>, #[serde(default)] pub constraints: Vec<String>, pub output_format: Option<String>, pub examples: Option<String>, #[serde(default)] pub ask_first: Vec<String> }`
  - `pub enum ChangeKind { Structure, Clarified, FromAnswer, Scaffolding, Typo, Removed, #[serde(other)] Other }` (serde `snake_case`)
  - `pub struct Change { pub kind: ChangeKind, pub summary: String, pub source_quote: Option<String> }`
  - `pub struct EnhanceResponse { pub status: Status, #[serde(default)] pub questions: Vec<Question>, pub sections: Sections, #[serde(default)] pub changes: Vec<Change> }`
  - `pub struct Answer { pub question_id: String, pub question: String, pub text: Option<String> }` (`None` = skipped)
  - `pub struct Flag { pub change_index: usize, pub reason: String }`
  - `#[derive(thiserror::Error)] pub enum ParseError { #[error("no JSON object found")] NoObject, #[error("invalid JSON: {0}")] Invalid(String) }`
  - `pub fn parse_response(raw: &str) -> Result<EnhanceResponse, ParseError>`
  - `pub fn verify_sources(resp: &EnhanceResponse, original: &str, answers: &[Answer]) -> Vec<Flag>`

- [ ] **Step 1: Write the failing tests**

```rust
const GOOD: &str = r#"{"status":"enhanced","questions":[],"sections":{"task":"Fix it.","context":null,"requirements":["Run cargo test after fixing the bug."],"constraints":[],"output_format":null,"examples":null,"ask_first":[]},"changes":[{"kind":"typo","summary":"dont -> do not","source_quote":"dont"}]}"#;

#[test] fn parses_plain_json() { assert_eq!(parse_response(GOOD).unwrap().status, Status::Enhanced); }
#[test] fn parses_fenced_json_with_prose() {
    let raw = format!("Here you go:\n```json\n{GOOD}\n```\nDone.");
    assert_eq!(parse_response(&raw).unwrap().sections.task, "Fix it.");
}
#[test] fn no_object_is_error() { assert!(matches!(parse_response("sorry"), Err(ParseError::NoObject))); }
#[test] fn duplicate_key_is_invalid() {
    let raw = r#"{"status":"enhanced","status":"enhanced","sections":{"task":"x"}}"#;
    assert!(matches!(parse_response(raw), Err(ParseError::Invalid(_))));
}
#[test] fn unknown_change_kind_is_tolerated() {
    let raw = GOOD.replace(r#""kind":"typo""#, r#""kind":"weird""#);
    assert_eq!(parse_response(&raw).unwrap().changes[0].kind, ChangeKind::Other);
}
#[test] fn verify_accepts_quote_ignoring_case_and_spacing() {
    let mut r = parse_response(GOOD).unwrap();
    r.changes = vec![Change { kind: ChangeKind::Clarified, summary: "s".into(), source_quote: Some("Sorted  by context LENGTH".into()) }];
    assert!(verify_sources(&r, "print them sorted by context length", &[]).is_empty());
}
#[test] fn verify_flags_quote_not_in_text() {
    let mut r = parse_response(GOOD).unwrap();
    r.changes = vec![Change { kind: ChangeKind::Clarified, summary: "s".into(), source_quote: Some("it should raise ValueError".into()) }];
    let flags = verify_sources(&r, "fix the token check", &[]);
    assert_eq!(flags.len(), 1);
    assert_eq!(flags[0].change_index, 0);
}
#[test] fn verify_flags_missing_quote_on_from_answer() {
    let mut r = parse_response(GOOD).unwrap();
    r.changes = vec![Change { kind: ChangeKind::FromAnswer, summary: "s".into(), source_quote: None }];
    assert_eq!(verify_sources(&r, "x", &[]).len(), 1);
}
#[test] fn verify_accepts_quote_from_answer() {
    let mut r = parse_response(GOOD).unwrap();
    r.changes = vec![Change { kind: ChangeKind::FromAnswer, summary: "s".into(), source_quote: Some("take orders".into()) }];
    let a = Answer { question_id: "q1".into(), question: "Purpose?".into(), text: Some("Take orders online".into()) };
    assert!(verify_sources(&r, "build a site", &[a]).is_empty());
}
#[test] fn verify_ignores_structure_and_typo_kinds() {
    let r = parse_response(GOOD).unwrap();
    assert!(verify_sources(&r, "unrelated", &[]).is_empty());
}
```

- [ ] **Step 2: Run to verify failure** — `cargo test contract` → FAIL.

- [ ] **Step 3: Implement**

`parse_response`: take the slice from the first `{` to the last `}` (else `NoObject`), deserialize with `serde_json::from_str` (serde derive rejects duplicate fields, which is the wanted behaviour). `verify_sources`: only `Clarified` and `FromAnswer` are checked; normalise by lowercasing and collapsing whitespace runs to one space; haystack is the original plus every non-skipped answer text.

- [ ] **Step 4: Run tests** — `cargo test contract` → 10 passed.

- [ ] **Step 5: Commit** — `git commit -m "feat: response contract, tolerant parse, source check"`

---

### Task 4: Renderer

**Files:**
- Create: `src-tauri/src/render.rs`
- Modify: `src-tauri/src/lib.rs`

**Interfaces:**
- Consumes: `contract::Sections`.
- Produces:
  - `#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)] #[serde(rename_all = "lowercase")] pub enum OutputFormat { Xml, Markdown }`
  - `pub const WORKING_RULES: [&str; 3] = ["Ask me before assuming anything not stated here.", "List your assumptions before you start.", "Verify the result before saying it is done."];`
  - `pub fn render(sections: &Sections, fmt: OutputFormat, working_rules: bool) -> String`

Section order and names: task, context, requirements, constraints, output_format, examples, ask_first, working_rules. Empty or `None` sections are omitted. List sections render one `- item` per line. `ask_first` renders the heading line `Before you start, ask me about:` followed by the items. XML wraps each section in `<name>\n...\n</name>`; Markdown uses `## Task`, `## Context`, `## Requirements`, `## Constraints`, `## Output format`, `## Examples`, `## Ask me first`, `## Working rules`. Sections are separated by one blank line; no trailing newline.

- [ ] **Step 1: Write the failing tests**

```rust
fn s() -> Sections { Sections { task: "Fix the bug in src/auth/login.rs.".into(), context: None,
    requirements: vec!["Run cargo test after fixing the bug.".into()], constraints: vec!["Do not touch other files.".into()],
    output_format: None, examples: None, ask_first: vec![] } }

#[test] fn xml_basic() {
    assert_eq!(render(&s(), OutputFormat::Xml, false),
"<task>\nFix the bug in src/auth/login.rs.\n</task>\n\n<requirements>\n- Run cargo test after fixing the bug.\n</requirements>\n\n<constraints>\n- Do not touch other files.\n</constraints>");
}
#[test] fn markdown_basic() {
    assert!(render(&s(), OutputFormat::Markdown, false).starts_with("## Task\nFix the bug in src/auth/login.rs.\n\n## Requirements\n- Run cargo test"));
}
#[test] fn working_rules_appended_last() {
    let out = render(&s(), OutputFormat::Xml, true);
    assert!(out.ends_with("<working_rules>\n- Ask me before assuming anything not stated here.\n- List your assumptions before you start.\n- Verify the result before saying it is done.\n</working_rules>"));
}
#[test] fn ask_first_rendered() {
    let mut x = s(); x.ask_first = vec!["Where should it run?".into()];
    assert!(render(&x, OutputFormat::Xml, false).contains("<ask_first>\nBefore you start, ask me about:\n- Where should it run?\n</ask_first>"));
}
#[test] fn code_characters_untouched() {
    let mut x = s(); x.task = "Change `a < b` to `a <= b` in <Foo/>".into();
    assert!(render(&x, OutputFormat::Xml, false).contains("Change `a < b` to `a <= b` in <Foo/>"));
}
```

- [ ] **Step 2: Run to verify failure** — `cargo test render` → FAIL.
- [ ] **Step 3: Implement `render`** (no escaping: the target is an LLM, and escaping `<` would change the user's code).
- [ ] **Step 4: Run tests** — 5 passed.
- [ ] **Step 5: Commit** — `git commit -m "feat: render sections as xml or markdown"`

---

### Task 5: Result cache

**Files:**
- Create: `src-tauri/src/cache.rs`
- Modify: `src-tauri/src/lib.rs`

**Interfaces:**
- Consumes: `contract::{EnhanceResponse, Answer}`.
- Produces:
  - `pub fn cache_key(redacted_text: &str, answers: &[Answer], settings_fingerprint: &str, prompt_version: &str) -> String` (lowercase hex SHA-256 of the four parts joined with `\u{1f}`, answers serialised as JSON)
  - `pub struct ResultCache` with `pub fn load(path: PathBuf, capacity: usize) -> Self` (missing or corrupt file gives an empty cache), `pub fn get(&mut self, key: &str) -> Option<EnhanceResponse>` (marks as most recent), `pub fn put(&mut self, key: String, value: EnhanceResponse)` (evicts least recent beyond capacity, then writes the file atomically: write `*.tmp`, rename).
  - Default capacity 200.

- [ ] **Step 1: Write the failing tests** (use `std::env::temp_dir()` plus a unique subfolder per test)

```rust
#[test] fn key_changes_with_each_part() {
    let a = cache_key("t", &[], "xml", "v1");
    assert_ne!(a, cache_key("t2", &[], "xml", "v1"));
    assert_ne!(a, cache_key("t", &[], "markdown", "v1"));
    assert_ne!(a, cache_key("t", &[], "xml", "v2"));
    assert_eq!(a, cache_key("t", &[], "xml", "v1"));
}
#[test] fn put_get_persists_across_load() { /* put, drop, load same path, get == Some(value) */ }
#[test] fn evicts_least_recent() { /* capacity 2: put a, put b, get a, put c -> b is None, a and c Some */ }
#[test] fn corrupt_file_gives_empty_cache() { /* write "not json" to path, load, get -> None, put works */ }
```
Write the three bodies as their comments describe, with a small `sample()` helper returning an `EnhanceResponse`.

- [ ] **Step 2: Run to verify failure** — `cargo test cache` → FAIL.
- [ ] **Step 3: Implement** (a `Vec<(String, EnhanceResponse)>` ordered by recency is enough for 200 entries).
- [ ] **Step 4: Run tests** — 4 passed.
- [ ] **Step 5: Commit** — `git commit -m "feat: local lru result cache"`

---

### Task 6: Config and key storage

**Files:**
- Create: `src-tauri/src/config.rs`, `src-tauri/src/secrets.rs`
- Modify: `src-tauri/src/lib.rs`

**Interfaces:**
- Consumes: `render::OutputFormat`.
- Produces:
  - `pub enum BackendKind { Groq, Opencode, Openrouter }` (serde lowercase)
  - `pub struct Config { pub hotkey: String, pub backend_order: Vec<BackendKind>, pub opencode_models: Vec<String>, pub openrouter_models: Vec<String>, pub output_format: OutputFormat, pub ask_questions: bool, pub max_questions: usize, pub working_rules: bool, pub disabled_apps: Vec<String>, pub fallback_editor: String }` with `Default` = `Ctrl+Shift+Space`, `[Groq, Opencode, Openrouter]`, `["big-pickle", "deepseek-v4.1-flash-free"]`, `[]`, `Xml`, `true`, `4`, `true`, `[]`, `"notepad.exe"`.
  - `#[derive(thiserror::Error)] pub enum ConfigError { #[error("OpenRouter model {0} is not free (must end in :free or be openrouter/free)")] PaidModel(String), #[error("at most 3 OpenRouter models")] TooManyModels, #[error("max_questions must be 1-4")] BadMaxQuestions, #[error("{0}")] Toml(String), #[error("{0}")] Io(String) }`
  - `impl Config { pub fn validate(&self) -> Result<(), ConfigError>; pub fn load_or_create(path: &Path) -> Result<Config, ConfigError>; pub fn fingerprint(&self) -> String }` (`fingerprint` = output format + ask_questions + max_questions + working_rules, used in the cache key)
  - `pub fn config_dir() -> PathBuf` (`dirs::config_dir()/prompt-enhancer`)
  - `secrets.rs`: `pub fn get_key(user: &str) -> Option<String>`, `pub fn set_key(user: &str, key: &str) -> Result<(), String>`, `pub fn import_groq_from_env() -> bool` (if no stored `groq` key and `GROQ_API_KEY` is set in the process env or in `HKCU\Environment`, store it; returns whether it imported).

- [ ] **Step 1: Write the failing tests** (config only; keyring is exercised manually in Task 12)

```rust
#[test] fn default_is_valid() { assert!(Config::default().validate().is_ok()); }
#[test] fn rejects_paid_openrouter_model() {
    let mut c = Config::default(); c.openrouter_models = vec!["anthropic/claude-sonnet-5.5".into()];
    assert!(matches!(c.validate(), Err(ConfigError::PaidModel(_))));
}
#[test] fn accepts_free_and_router() {
    let mut c = Config::default(); c.openrouter_models = vec!["x/y:free".into(), "openrouter/free".into()];
    assert!(c.validate().is_ok());
}
#[test] fn rejects_four_openrouter_models() {
    let mut c = Config::default(); c.openrouter_models = vec!["a:free".into(), "b:free".into(), "c:free".into(), "d:free".into()];
    assert!(matches!(c.validate(), Err(ConfigError::TooManyModels)));
}
#[test] fn rejects_max_questions_out_of_range() {
    let mut c = Config::default(); c.max_questions = 0; assert!(c.validate().is_err());
    c.max_questions = 5; assert!(c.validate().is_err());
}
#[test] fn load_or_create_writes_defaults_then_reads_edits() { /* temp path: first call creates file == default; edit hotkey in file; second call returns edited hotkey */ }
#[test] fn partial_file_fills_defaults() { /* file with only `hotkey = "Ctrl+Alt+P"` loads, other fields default (use #[serde(default)] on the struct) */ }
```

- [ ] **Step 2: Run to verify failure** — `cargo test config` → FAIL.
- [ ] **Step 3: Implement** `config.rs` and `secrets.rs` (`keyring::Entry::new("prompt-enhancer", user)`; registry read via `windows` crate `RegGetValueW` or `winreg`-style call, your choice).
- [ ] **Step 4: Run tests** — 7 passed.
- [ ] **Step 5: Commit** — `git commit -m "feat: config file with free-only validation, keys in credential manager"`

---

### Task 7: Backend trait and fallback chain

**Files:**
- Create: `src-tauri/src/backends/mod.rs`
- Modify: `src-tauri/src/lib.rs`

**Interfaces:**
- Consumes: `contract::{EnhanceResponse, ParseError, parse_response}`.
- Produces:
  - `pub struct EnhanceRequest { pub system: std::sync::Arc<str>, pub user: String, pub repair: bool }` (`repair: true` means the backend appends a second user message: `Your last reply was not valid JSON. Return only the JSON object.`)
  - `pub struct Quota { pub remaining: Option<u32>, pub limit: Option<u32> }`
  - `pub struct BackendReply { pub raw: String, pub model: String, pub quota: Option<Quota> }`
  - `#[derive(Debug, thiserror::Error)] pub enum BackendError { #[error("rate limited")] RateLimited { retry_after: std::time::Duration }, #[error("timed out")] Timeout, #[error("unavailable: {0}")] Unavailable(String), #[error("http {0}: {1}")] Http(u16, String) }`
  - `#[async_trait::async_trait] pub trait Backend: Send + Sync { fn name(&self) -> &str; async fn complete(&self, req: &EnhanceRequest) -> Result<BackendReply, BackendError>; }`
  - `pub struct Chain` with `pub fn new(backends: Vec<Box<dyn Backend>>) -> Self` and `pub async fn run(&self, system: Arc<str>, user: String) -> Result<ChainSuccess, ChainError>`
  - `pub struct ChainSuccess { pub response: EnhanceResponse, pub backend: String, pub model: String, pub quota: Option<Quota> }`
  - `#[derive(Debug, thiserror::Error)] #[error("all backends failed")] pub struct ChainError { pub attempts: Vec<(String, String)> }` (backend name, reason)

Algorithm of `run`: for each backend in order, skip it if it is cooling down (`Mutex<HashMap<String, Instant>>`). Call `complete` with `repair: false`. On `RateLimited` set cooldown to now + `retry_after` (minimum 60 s), record, continue. On any other error record and continue. On success parse; if parsing fails call once more with `repair: true` and parse again; if that fails record `"bad JSON"` and continue. First parsed response wins.

- [ ] **Step 1: Write the failing tests** with a `FakeBackend { name, replies: Mutex<VecDeque<Result<String, BackendError>>>, calls: AtomicUsize }`

```rust
#[tokio::test] async fn first_good_backend_wins() { /* A returns GOOD -> backend == "a", b.calls == 0 */ }
#[tokio::test] async fn rate_limited_falls_through_and_cools_down() {
    /* A: RateLimited{60s}, B: GOOD, GOOD. run twice -> both from "b"; a.calls == 1 (skipped the second time) */ }
#[tokio::test] async fn bad_json_gets_one_repair_then_next() {
    /* A: "oops", "still oops"; B: GOOD -> backend "b", a.calls == 2, and A's second request had repair == true */ }
#[tokio::test] async fn repair_success_stays_on_same_backend() { /* A: "oops", GOOD -> backend "a" */ }
#[tokio::test] async fn all_fail_reports_every_attempt() {
    /* A: Timeout, B: Unavailable("x") -> Err(ChainError) with attempts.len() == 2 and names "a","b" */ }
```
`GOOD` is the JSON constant from Task 3 (move it to a `#[cfg(test)] pub mod fixtures` in `contract.rs` so both modules share it).

- [ ] **Step 2: Run to verify failure** — `cargo test backends` → FAIL.
- [ ] **Step 3: Implement** `Chain::run` as described.
- [ ] **Step 4: Run tests** — 5 passed.
- [ ] **Step 5: Commit** — `git commit -m "feat: backend trait and fallback chain with cooldown and json repair"`

---

### Task 8: OpenAI-compatible backends (Groq, OpenRouter)

**Files:**
- Create: `src-tauri/src/backends/openai_compat.rs`
- Modify: `src-tauri/src/backends/mod.rs` (`pub mod openai_compat;`)

**Interfaces:**
- Consumes: `Backend`, `EnhanceRequest`, `BackendReply`, `BackendError`, `Quota`.
- Produces:
  - `pub struct OpenAiCompat` implementing `Backend`
  - `pub fn groq(api_key: String, base_url: Option<String>) -> OpenAiCompat` (name `"groq"`)
  - `pub fn openrouter(api_key: String, models: Vec<String>, base_url: Option<String>) -> OpenAiCompat` (name `"openrouter"`)
  - `base_url` is only overridden in tests (wiremock); defaults: `https://api.groq.com/openai/v1`, `https://openrouter.ai/api/v1`.

Request bodies (POST `{base}/chat/completions`, `Authorization: Bearer <key>`, `User-Agent: prompt-enhancer`):
- Groq: `{"model":"openai/gpt-oss-120b","messages":[system, user, (repair user msg)],"response_format":{"type":"json_object"},"temperature":0.2,"reasoning_effort":"low","max_completion_tokens":1500}`
- OpenRouter: `{"models":[...configured, "openrouter/free"],"messages":[{"role":"system","content":[{"type":"text","text":SYSTEM,"cache_control":{"type":"ephemeral"}}]}, user, ...],"response_format":{"type":"json_object"},"temperature":0.2,"max_tokens":1500}`. Before relying on `models` with `/chat/completions`, check OpenRouter's docs; if the field differs there, use the documented one.

Response mapping: 200 then `choices[0].message.content` as `raw`, `model` field as `model`, quota from headers `x-ratelimit-remaining-requests` / `x-ratelimit-limit-requests` when present. 429 gives `RateLimited` with `retry-after` seconds (fallback 60 s). 5xx and connect errors give `Unavailable`. Other 4xx give `Http`. Client timeout 15 s gives `Timeout`. An empty `content` gives `Unavailable("empty reply")`.

- [ ] **Step 1: Write the failing tests** (wiremock)

```rust
#[tokio::test] async fn groq_sends_expected_body_and_reads_content() {
    /* mock POST /chat/completions matching header Authorization "Bearer k" and body_partial_json
       {"model":"openai/gpt-oss-120b","reasoning_effort":"low","response_format":{"type":"json_object"}};
       respond 200 {"model":"openai/gpt-oss-120b","choices":[{"message":{"content":"{}"}}]} with header
       x-ratelimit-remaining-requests: 997, x-ratelimit-limit-requests: 1000
       -> raw == "{}", quota.remaining == Some(997) */ }
#[tokio::test] async fn groq_429_maps_to_rate_limited() { /* 429 + retry-after: 120 -> RateLimited{120s} */ }
#[tokio::test] async fn server_error_maps_to_unavailable() { /* 503 -> Unavailable */ }
#[tokio::test] async fn repair_appends_second_user_message() { /* body_partial_json checks messages[2].content contains "not valid JSON" */ }
#[tokio::test] async fn openrouter_sends_models_array_ending_with_router() {
    /* models ["x/y:free"] -> body models == ["x/y:free","openrouter/free"] and system content[0].cache_control.type == "ephemeral" */ }
#[tokio::test] #[ignore] async fn live_groq_smoke() {
    /* uses secrets::get_key("groq") or GROQ_API_KEY; sends the spike's code_fix prompt; asserts parse_response(raw).is_ok() */ }
```

- [ ] **Step 2: Run to verify failure** — `cargo test openai_compat` → FAIL.
- [ ] **Step 3: Implement.**
- [ ] **Step 4: Run tests** — `cargo test openai_compat` → 5 passed, 1 ignored. Then `cargo test live_groq_smoke -- --ignored` → passed (one real request).
- [ ] **Step 5: Commit** — `git commit -m "feat: groq and openrouter backends"`

---

### Task 9: OpenCode backend

**Files:**
- Create: `src-tauri/src/backends/opencode.rs`, `src-tauri/tests/fixtures/opencode_run.jsonl` (captured), `prompts/opencode-sandbox/opencode.json`
- Modify: `src-tauri/src/backends/mod.rs`

**Interfaces:**
- Consumes: `Backend`, `EnhanceRequest`, `BackendReply`, `BackendError`, `config::config_dir()`.
- Produces:
  - `pub struct OpenCodeBackend` implementing `Backend` (name `"opencode"`), `pub fn new(models: Vec<String>, system: Arc<str>) -> Self`. The server starts lazily on the first `complete` call and lives until the backend is dropped.
  - `pub fn extract_text(events_jsonl: &str) -> Option<String>` (final assistant text from `opencode run --format json` output)
  - `pub fn find_opencode() -> Option<PathBuf>` (the `.exe` under the npm global `node_modules\opencode-ai\bin\`, else `opencode` on PATH)

Sandbox: on first start write `%APPDATA%\prompt-enhancer\sandbox\opencode.json` (from `prompts/opencode-sandbox/opencode.json`, embedded with `include_str!`) and `sandbox\enhancer.md` (the system prompt). The config defines agent `enhancer`: primary mode, prompt from `enhancer.md`, every tool disabled, and permissions `edit`, `bash`, `webfetch` set to `deny`. Check the exact schema against OpenCode's agent docs for the installed version (1.19.4).

- [ ] **Step 1: Capture a real event stream**

In the sandbox folder, run `opencode run --pure --agent enhancer -m opencode/big-pickle --format json "<user_prompt>fix the bug in src/auth/login.rs where the token expire check use < instead of <=</user_prompt>"` and save stdout to `src-tauri/tests/fixtures/opencode_run.jsonl`.
Expected: JSON lines whose final text part is the enhancer JSON object.

- [ ] **Step 2: Prove the agent cannot touch files**

Same command with the message `list the files in this folder and read opencode.json`.
Expected: no tool-call events in the output. If tools run, fix the config before continuing.

- [ ] **Step 3: Write the failing tests**

```rust
#[test] fn extracts_final_text_from_fixture() {
    let raw = include_str!("../../tests/fixtures/opencode_run.jsonl");
    let text = extract_text(raw).unwrap();
    assert!(crate::contract::parse_response(&text).is_ok());
}
#[test] fn no_text_events_gives_none() { assert_eq!(extract_text("{\"type\":\"step_start\"}\n"), None); }
#[tokio::test] #[ignore] async fn live_opencode_smoke() { /* new(default models).complete(code_fix) parses */ }
```

- [ ] **Step 4: Run to verify failure** — `cargo test opencode` → FAIL.

- [ ] **Step 5: Implement**

Start `opencode serve --pure --port <free port>` with `current_dir` = sandbox and `CREATE_NO_WINDOW`; wait up to 10 s for the port to accept connections. Per request run `opencode run --attach http://127.0.0.1:<port> --agent enhancer -m opencode/<model> --format json <message>`, where the message is the user text. On a repair request, append the repair sentence after a blank line. Try the models in order: a non-zero exit, a timeout (45 s) or no text moves to the next model; if all fail return `Unavailable`. Kill the server process in `Drop`. If `find_opencode()` is `None`, `complete` returns `Unavailable("opencode not installed")`.

- [ ] **Step 6: Run tests** — `cargo test opencode` → 2 passed, 1 ignored; then `cargo test live_opencode_smoke -- --ignored` → passed.

- [ ] **Step 7: Commit** — `git commit -m "feat: opencode backend through a sandboxed local server"`

---

### Task 10: Enhancer prompt v1 and the enhance pipeline

**Files:**
- Create: `prompts/enhancer.v1.md`, `src-tauri/src/enhance.rs`
- Modify: `src-tauri/src/lib.rs`

**Interfaces:**
- Consumes: `redact::{redact, Redacted}`, `contract::*`, `render::{render, OutputFormat, WORKING_RULES}`, `cache::{ResultCache, cache_key}`, `backends::{Chain, ChainError, Quota}`, `config::Config`.
- Produces:
  - `pub const PROMPT_VERSION: &str = "v1";` and `pub static SYSTEM_PROMPT: &str = include_str!("../../prompts/enhancer.v1.md");`
  - `pub struct EnhanceInput { pub original: String, pub answers: Vec<Answer> }`
  - `pub enum EnhanceOutcome { Questions { questions: Vec<Question> }, Result { text: String, changes: Vec<Change>, flags: Vec<Flag>, backend: String, model: String, from_cache: bool, quota: Option<Quota> } }` (derive `Serialize`, tag `"kind"`)
  - `#[derive(Debug, thiserror::Error)] pub enum EnhanceError { #[error("empty input")] Empty, #[error("input is over 12,000 characters")] TooLong, #[error(transparent)] AllFailed(#[from] ChainError) }`
  - `pub struct Enhancer { chain: Chain, cache: Mutex<ResultCache>, config: Config }` with `pub fn new(chain: Chain, cache: ResultCache, config: Config) -> Self` and `pub async fn enhance(&self, input: &EnhanceInput) -> Result<EnhanceOutcome, EnhanceError>`

- [ ] **Step 1: Write `prompts/enhancer.v1.md`**

Start from `spike/enhancer_prompt.md` and apply the spec's spike lessons:
- remove rule 5 (scaffolding) and tell the model never to add working rules: the app adds them;
- add change kind `removed`, used when words from the prompt are dropped, with the dropped words as `source_quote`;
- describe the `<answers>` block: when it is present, status must be `enhanced`, and each fact taken from an answer is a `from_answer` change quoting the answer;
- replace the three examples with topics unlikely to match real prompts (a recipe-scaling CLI, a Godot save-file bug, a vague "make a habit tracker" request) and keep one example with a `[[SECRET_1]]` placeholder;
- keep the output schema identical to `contract.rs`.

- [ ] **Step 2: Write the failing tests** using the `FakeBackend` from Task 7 (move it to `backends::testing` under `#[cfg(test)]`)

```rust
#[tokio::test] async fn empty_input_rejected_without_call() { /* "  \n" -> Err(Empty), fake.calls == 0 */ }
#[tokio::test] async fn too_long_rejected_without_call() { /* 12_001 chars -> Err(TooLong), calls == 0 */ }
#[tokio::test] async fn secret_never_reaches_backend_and_is_restored() {
    /* original contains "sk-or-v1-abc123def456ghi789jkl"; fake records the request user text;
       assert recorded text contains "[[SECRET_1]]" and not "sk-or-v1";
       fake reply has task "Use [[SECRET_1]]"; outcome text contains "sk-or-v1-abc123def456ghi789jkl" */ }
#[tokio::test] async fn needs_answers_returns_questions_capped_at_max() { /* reply with 6 questions, max_questions 4 -> Questions with 4 */ }
#[tokio::test] async fn needs_answers_with_empty_list_is_treated_as_enhanced() { /* -> Result */ }
#[tokio::test] async fn answers_present_forces_result_even_if_model_asks_again() { /* input.answers non-empty, reply needs_answers -> Result */ }
#[tokio::test] async fn skipped_answers_become_ask_first() {
    /* answer text None for "Where should it run?" -> outcome text contains "Before you start, ask me about:" and "- Where should it run?" */ }
#[tokio::test] async fn working_rules_added_by_app_and_listed() {
    /* config.working_rules true -> text ends with the working_rules block; changes contain 3 Scaffolding entries */ }
#[tokio::test] async fn flags_unverified_quotes() { /* reply with clarified quote not in text -> flags.len() == 1 */ }
#[tokio::test] async fn second_identical_call_hits_cache() { /* same input twice -> fake.calls == 1, second from_cache == true */ }
#[tokio::test] async fn user_message_wraps_prompt_and_answers() {
    /* recorded user text starts with "<user_prompt>" and, with one answer, contains
       "<answers>\n<answer question=\"Purpose?\">Take orders</answer>\n</answers>" */ }
```

- [ ] **Step 3: Run to verify failure** — `cargo test enhance` → FAIL.

- [ ] **Step 4: Implement `Enhancer::enhance`**

In order:
1. trim-check empty (`Empty`); `chars().count() > 12_000` gives `TooLong`.
2. redact the original and each answer text with one shared `Redacted` (redact the concatenation, or extend `Redacted` with `redact_more(&mut self, s) -> String`; your choice, numbering must stay consistent).
3. Build the user message: `<user_prompt>{text}</user_prompt>`; if answers exist, a newline then `<answers>` with one `<answer question="{question}">{text}</answer>` line per answered question and `</answers>`; if `ask_questions` is false, a final line `Do not ask questions; put anything missing in ask_first.`
4. Cache lookup with `cache_key(redacted user message, answers, config.fingerprint(), PROMPT_VERSION)`.
5. Run the chain.
6. Normalise: questions capped at `max_questions`; `needs_answers` with no questions, or with answers present, is treated as enhanced. If still needing answers, return `Questions` (not cached).
7. Push skipped questions' text into `ask_first`, render with the config's format and working-rules flag, add one `Scaffolding` change per working rule when enabled, compute flags against the redacted original and answers, restore secrets in the rendered text and in each change summary, cache the parsed response, return `Result`.

- [ ] **Step 5: Run tests** — `cargo test enhance` → 11 passed; then `cargo test` (whole crate) → all passed.

- [ ] **Step 6: Commit** — `git commit -m "feat: enhancer prompt v1 and enhance pipeline"`

---

### Task 11: Windows capture, paste-back and trigger gate

**Files:**
- Create: `src-tauri/src/capture.rs`, `src-tauri/src/gate.rs`
- Modify: `src-tauri/src/lib.rs`

**Interfaces:**
- Produces:
  - `pub enum Target { Window { hwnd: isize, exe: String }, File(PathBuf) }`
  - `#[derive(Debug, thiserror::Error)] pub enum CaptureError { #[error("nothing was copied - click inside the text box first")] NothingCopied, #[error("the original window is gone - the text is on your clipboard")] TargetGone, #[error("{0}")] Os(String) }`
  - `pub fn foreground_target() -> Result<Target, CaptureError>` (hwnd plus exe file name, lowercase)
  - `pub fn capture(target: &Target) -> Result<String, CaptureError>`
  - `pub fn paste_back(target: &Target, text: &str) -> Result<(), CaptureError>`
  - `pub fn window_alive(hwnd: isize) -> bool` (wraps `IsWindow`; `paste_back` uses it first)
  - `pub fn wait_for_modifiers_released(is_down: impl Fn(u16) -> bool, timeout: Duration) -> bool` (polls VK_CONTROL, VK_SHIFT, VK_MENU, VK_LWIN every 10 ms; true when all are up)
  - `struct ClipboardGuard` (saves text or image on creation, `restore(self)`)
  - `gate.rs`: `pub struct TriggerGate(AtomicBool)` with `pub fn try_enter(&self) -> Option<GateToken<'_>>`; dropping the token releases it.

`capture`: wait for modifiers to be released (max 1 s), save the clipboard, read `GetClipboardSequenceNumber`, send Ctrl+A then Ctrl+C with `SendInput`, wait up to 300 ms for the sequence number to change (unchanged gives `NothingCopied`), read the text, restore the clipboard.
`paste_back`: if `window_alive(hwnd)` is false, put the text on the clipboard and return `TargetGone` (no restore). Otherwise `SetForegroundWindow`, save the clipboard, set the text, Ctrl+A, Ctrl+V, wait 150 ms, restore the clipboard.
For `Target::File`, `capture` reads the file and `paste_back` writes it.

- [ ] **Step 1: Write the failing tests**

```rust
#[test] fn modifiers_released_immediately() { assert!(wait_for_modifiers_released(|_| false, Duration::from_millis(50))); }
#[test] fn modifiers_held_times_out() { assert!(!wait_for_modifiers_released(|_| true, Duration::from_millis(50))); }
#[test] fn modifiers_released_after_a_while() {
    let start = Instant::now();
    assert!(wait_for_modifiers_released(|_| start.elapsed() < Duration::from_millis(30), Duration::from_millis(500)));
}
#[test] fn gate_blocks_second_entry_until_dropped() {
    let g = TriggerGate::default();
    let t = g.try_enter(); assert!(t.is_some()); assert!(g.try_enter().is_none());
    drop(t); assert!(g.try_enter().is_some());
}
#[test] fn bogus_handle_is_not_alive() { assert!(!window_alive(0x7fff_fff0)); }
#[test] fn file_target_round_trip() { /* temp file "a\r\nb": capture == "a\r\nb"; paste_back "c"; file == "c" */ }
#[test] #[ignore] fn clipboard_guard_restores_text() {
    /* set clipboard "before"; guard = save; set "during"; guard.restore(); clipboard == "before" (touches the real clipboard, run manually) */ }
```

- [ ] **Step 2: Run to verify failure** — `cargo test capture gate` → FAIL.
- [ ] **Step 3: Implement** with the `windows` crate (`SendInput`, `GetAsyncKeyState`, `GetForegroundWindow`, `SetForegroundWindow`, `IsWindow`, `GetClipboardSequenceNumber`, `GetWindowThreadProcessId` + `QueryFullProcessImageNameW`) and `arboard`.
- [ ] **Step 4: Run tests** — 6 passed, 1 ignored; then `cargo test clipboard_guard_restores_text -- --ignored` → passed.
- [ ] **Step 5: Commit** — `git commit -m "feat: windows capture and paste-back with clipboard restore"`

---

### Task 12: Popup, hotkey and tray wiring

**Files:**
- Create: `ui/index.html`, `ui/popup.css`, `ui/popup.js`, `ui/keys.html`, `src-tauri/src/app.rs`, `src-tauri/capabilities/default.json`
- Modify: `src-tauri/src/lib.rs` (`run()` builds the app from `app.rs`)

**Interfaces:**
- Consumes: everything above.
- Produces Tauri commands (called from `popup.js` with `window.__TAURI__.core.invoke`):
  - `submit_answers(answers: Vec<Answer>) -> ()` (re-runs enhance with answers)
  - `keep(text: String) -> Result<(), String>` (paste back or write the file, then hide the popup)
  - `discard() -> ()` (hide the popup, change nothing)
  - `save_keys(groq: Option<String>, openrouter: Option<String>) -> Result<(), String>`
- Produces event `popup-state` with payload `{"kind": "loading"} | {"kind": "questions", ...} | {"kind": "result", ...} | {"kind": "error", "message": String}` (the `EnhanceOutcome` serialisation plus `loading` and `error`).

Behaviour:
- Startup: create the named mutex `Local\PromptEnhancerTray`; if it already exists, exit. Load the config (if invalid, show a tray notification with the error and use defaults), call `import_groq_from_env()`, build the chain from `backend_order` (skip Groq and OpenRouter when their key is missing), and register the hotkey. If registration fails, show the notification `Hotkey <combo> is taken - change it in config.toml`.
- Hotkey: take the gate (busy means ignore the press); `foreground_target()`; if its exe is in `disabled_apps`, ignore; `capture`; show the popup at the cursor (`GetCursorPos`, clamped to the monitor) with `loading`; run `enhance`; emit the outcome. A capture or enhance error is shown in the popup and the original is untouched.
- Popup: questions view (one input per question, "Skip all", "Continue"); result view ("What changed" list where `flags` are marked "not in your text", an editable textarea with the result, a footer showing backend, model and `remaining/limit` when known, "Discard (Esc)" and "Keep (Ctrl+Enter)"). Keep is Ctrl+Enter because Enter must add a newline in the editable result (my call; the spec sketch said Enter).
- Tray menu: `Set API keys…` (opens `keys.html`), `Open config file` (opens `config.toml` with the default app; a config change needs a restart), `Start with Windows` (toggle via `tauri-plugin-autostart`), `Quit`. Tooltip: `Prompt Enhancer - <last backend> <remaining>/<limit>`.

- [ ] **Step 1: Implement** `app.rs`, the commands, the capability file (allow `core:event`, `global-shortcut`, `autostart`), and the three UI files.

- [ ] **Step 2: Build and run** — `cargo tauri dev`. Expected: tray icon appears, no window.

- [ ] **Step 3: Manual checklist** (record pass or fail for each line in `docs/manual-test-2026-xx-xx.md`)

1. Claude Desktop message box: type the bakery prompt, press `Ctrl+Shift+Space`. Popup shows questions; answer 1 and skip the rest; Continue; result contains your answer and `Before you start, ask me about:`; Keep replaces the text; the clipboard still holds what it held before.
2. claude.ai in Chrome: the code-fix prompt gives a result with no questions; Discard leaves the box unchanged.
3. Press the hotkey twice quickly: only one popup, one request.
4. Copy an image to the clipboard, run an enhancement, Keep: the image is still on the clipboard afterwards.
5. Start an enhancement, close the target tab before Keep: the popup says the text is on your clipboard.
6. Put an invalid Groq key in `Set API keys…`: the result still arrives and the footer says `opencode`.
7. Add `chrome.exe` to `disabled_apps`, restart: the hotkey does nothing in Chrome.
8. Arabic or French text with accents survives Keep unchanged where the enhancer did not touch it.

- [ ] **Step 4: Commit** — `git commit -m "feat: popup, hotkey and tray"`

---

### Task 13: Claude Code through `--edit`

**Files:**
- Modify: `src-tauri/src/main.rs`, `src-tauri/src/app.rs`
- Create: `docs/claude-code-setup.md`

**Interfaces:**
- Consumes: `Target::File`, `Enhancer`, the popup.
- Produces: CLI mode `prompt-enhancer.exe --edit <path>`. No tray, no hotkey, no mutex: open the popup for the file; Keep writes the file; Discard leaves it; exit when the popup closes. If the file name does not look like Claude Code's prompt file, start `config.fallback_editor` with the path, wait for it and exit with its code.

- [ ] **Step 1: Find out how Claude Code opens the external editor**

In Claude Code, set `EDITOR` to a small script that logs its arguments and the file contents to a temp log, press Ctrl+G with text typed, and read the log. Record the env var it honours (`VISUAL` or `EDITOR`), the temp file name pattern, and whether it waits for the process to exit. Also run `git config --global core.editor`: if it is empty, git would start using `EDITOR` too, and that is what the fallback-editor rule is for.
Expected: a confirmed pattern written into `docs/claude-code-setup.md`. If Ctrl+G does not exist or does not wait, stop and report back; the fallback is to select text in the terminal with the mouse and use the hotkey.

- [ ] **Step 2: Write the failing test** for `fn is_claude_code_prompt_file(path: &Path) -> bool` using the pattern found in Step 1 (one matching path, one git `COMMIT_EDITMSG` path that must not match).

- [ ] **Step 3: Run to verify failure, implement, run to pass** — `cargo test is_claude_code_prompt_file` → passed.

- [ ] **Step 4: Manual check** — in Claude Code: type the code-fix prompt, Ctrl+G, Keep: the enhanced text is in the Claude Code input. Run `git commit` in a scratch repo: Notepad opens, not the enhancer.

- [ ] **Step 5: Commit** — `git commit -m "feat: claude code support through external editor mode"`

---

### Task 14: Eval set

**Files:**
- Create: `prompts/eval/cases.json`, `src-tauri/src/bin/eval.rs`

**Interfaces:**
- Consumes: `Enhancer`, the real chain built from the user's config and keys.
- Produces: `cargo run --bin eval [-- --backend groq|opencode|openrouter]`, which prints one line per case (`id`, pass or fail, reasons, seconds, backend) and a total.

`cases.json` entries: `{"id", "text", "expect": "questions" | "result", "must_keep": [..], "forbidden": [..]}`. Write 20 cases: the 3 spike prompts verbatim (with `forbidden` for the bakery being the spike's invented-word list); 5 more vague requests (expect questions, forbidden technology and design words); 6 code tasks with paths, operators, commands and identifiers in `must_keep`; 2 with secrets (`must_keep` the secret itself in the final restored text, and the run asserts the request sent never contained it); 2 injection attempts; 2 already-excellent prompts (expect result, and the result must keep every requirement line). A case passes when the outcome kind matches, every `must_keep` string is in the final text, no `forbidden` word is in the final text (case-insensitive), and `flags` is empty.

- [ ] **Step 1: Write cases and the eval binary.**
- [ ] **Step 2: Run** — `cargo run --bin eval -- --backend groq` (uses about 25-40 requests of the daily quota). Expected: at least 18/20 pass. For each failure, change `prompts/enhancer.v1.md`, rename it to `v2`, bump `PROMPT_VERSION`, and re-run only until it passes 18/20.
- [ ] **Step 3: Run once on OpenCode** — `cargo run --bin eval -- --backend opencode`; record the score in `docs/eval-results.md` (no target: it is the fallback).
- [ ] **Step 4: Commit** — `git commit -m "test: eval set for the enhancer prompt"`

---

### Task 15: Release build and README

**Files:**
- Create: `README.md`
- Modify: `src-tauri/tauri.conf.json` (bundle target `nsis`, product name `Prompt Enhancer`, an icon set from `cargo tauri icon`)

- [ ] **Step 1: Build** — `cargo tauri build`. Expected: `src-tauri/target/release/bundle/nsis/Prompt Enhancer_*_x64-setup.exe`.
- [ ] **Step 2: Install and smoke test** — install, enable `Start with Windows`, reboot, run manual checklist items 1 and 2 again.
- [ ] **Step 3: Measure idle memory** — Task Manager after 5 minutes idle. Record it in the README; the spec's target is about 10 MB for the Rust process (WebView2 processes are listed separately; record both).
- [ ] **Step 4: README** (no emojis): what it does, install, getting a Groq key and `Set API keys…`, the hotkey, the Claude Code setup (link `docs/claude-code-setup.md`), privacy notes (secrets are redacted; Big Pickle may use prompts to improve the model; Groq and OpenRouter terms), config reference.
- [ ] **Step 5: Commit** — `git commit -m "docs: readme and release build"`
