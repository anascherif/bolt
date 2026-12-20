use crate::capture::split_reply;
use serde_json::Value;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

pub const BLOCK_CAP: usize = 4_000;
pub const FIRST_PROMPT_CAP: usize = 1_000;
pub const RECENT_PROMPT_CAP: usize = 600;
pub const LAST_REPLY_CAP: usize = 800;
const TITLE_CAP: usize = 200;
const PROJECT_CAP: usize = 400;
const LABEL_CAP: usize = 60;
const RECENT_COUNT: usize = 3;
const HEAD_BYTES: u64 = 256 * 1024;
// Transcripts reach 80 MB and more; everything but the first prompt is near the end.
const TAIL_BYTES: u64 = 2 * 1024 * 1024;
const FRESH: Duration = Duration::from_secs(10 * 60);
const DEPS_PER_MANIFEST: usize = 15;
const MANIFESTS: [&str; 11] = [
    "Cargo.toml",
    "package.json",
    "pyproject.toml",
    "requirements.txt",
    "go.mod",
    "pom.xml",
    "build.gradle",
    "build.gradle.kts",
    "Gemfile",
    "composer.json",
    "project.godot",
];
const SKIPPED_DIRS: [&str; 6] = ["node_modules", "target", "dist", "build", "vendor", "venv"];

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Stage {
    #[default]
    Start,
    FollowUp,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct ConversationContext {
    pub stage: Stage,
    pub title: Option<String>,
    pub project: Option<String>,
    pub first_prompt: Option<String>,
    pub recent_prompts: Vec<String>,
    pub last_reply: Option<String>,
}

fn head_cut(s: &str, n: usize) -> String {
    if s.chars().count() <= n {
        return s.to_string();
    }
    s.chars().take(n).collect::<String>() + "…"
}

fn tail_cut(s: &str, n: usize) -> String {
    let len = s.chars().count();
    if len <= n {
        return s.to_string();
    }
    "…".to_string() + &s.chars().skip(len - n).collect::<String>()
}

impl ConversationContext {
    pub fn is_empty(&self) -> bool {
        self.title.is_none()
            && self.project.is_none()
            && self.first_prompt.is_none()
            && self.recent_prompts.is_empty()
            && self.last_reply.is_none()
    }

    pub fn capped(mut self) -> Self {
        self.title = self.title.map(|t| head_cut(&t, TITLE_CAP));
        self.project = self.project.map(|p| head_cut(&p, PROJECT_CAP));
        self.first_prompt = self.first_prompt.map(|p| head_cut(&p, FIRST_PROMPT_CAP));
        self.recent_prompts = self.recent_prompts.iter().map(|p| head_cut(p, RECENT_PROMPT_CAP)).collect();
        // The end of a reply is where it concludes.
        self.last_reply = self.last_reply.map(|r| tail_cut(&r, LAST_REPLY_CAP));
        self
    }

    pub fn label(&self) -> String {
        let source = self.title.as_ref().or(self.first_prompt.as_ref()).or(self.recent_prompts.last());
        source.map(|s| head_cut(s.trim(), LABEL_CAP)).unwrap_or_default()
    }

    fn build(&self, recent: &[String], reply: Option<&String>) -> String {
        let stage = match self.stage {
            Stage::Start => "start",
            Stage::FollowUp => "follow_up",
        };
        let mut out = format!("<conversation stage=\"{stage}\">\n");
        let mut tag = |name: &str, body: Option<&String>| {
            if let Some(b) = body {
                out.push_str(&format!("<{name}>{b}</{name}>\n"));
            }
        };
        tag("title", self.title.as_ref());
        tag("project", self.project.as_ref());
        tag("first_prompt", self.first_prompt.as_ref());
        if !recent.is_empty() {
            out.push_str("<recent_prompts>\n");
            for p in recent {
                out.push_str(&format!("<prompt>{p}</prompt>\n"));
            }
            out.push_str("</recent_prompts>\n");
        }
        if let Some(r) = reply {
            out.push_str(&format!("<last_reply>{r}</last_reply>\n"));
        }
        out.push_str("</conversation>");
        out
    }

    pub fn to_block(&self) -> String {
        if self.is_empty() {
            return String::new();
        }
        let capped = self.clone().capped();
        let mut recent = capped.recent_prompts.clone();
        let mut reply = capped.last_reply.clone();
        loop {
            let block = capped.build(&recent, reply.as_ref());
            if block.chars().count() <= BLOCK_CAP {
                return block;
            }
            if recent.len() > 1 {
                recent.remove(0);
            } else if reply.is_some() {
                reply = None;
            } else {
                return block;
            }
        }
    }
}

enum Record {
    Prompt(String),
    Title(String),
    Reply(String),
}

fn flag(v: &Value, key: &str) -> bool {
    v.get(key).and_then(Value::as_bool).unwrap_or(false)
}

fn texts(content: &Value) -> Option<String> {
    let blocks = content.as_array()?;
    let mut parts = Vec::new();
    for b in blocks {
        if b.get("type").and_then(Value::as_str) != Some("text") {
            return None;
        }
        parts.push(b.get("text").and_then(Value::as_str)?);
    }
    Some(parts.join("\n"))
}

// The transcript format is Claude Code's own and undocumented: anything unexpected is skipped.
fn record(line: &str) -> Option<Record> {
    let v: Value = serde_json::from_str(line).ok()?;
    match v.get("type").and_then(Value::as_str)? {
        "ai-title" => v.get("aiTitle").and_then(Value::as_str).map(|t| Record::Title(t.trim().to_string())),
        "user" if !flag(&v, "isMeta") && !flag(&v, "isCompactSummary") && !flag(&v, "isSidechain") => {
            let content = v.get("message")?.get("content")?;
            let text = match content {
                Value::String(s) => s.clone(),
                other => texts(other)?,
            };
            let text = text.trim();
            (!text.is_empty() && !text.starts_with('<')).then(|| Record::Prompt(text.to_string()))
        }
        "assistant" if !flag(&v, "isSidechain") => {
            let blocks = v.get("message")?.get("content")?.as_array()?;
            let text: Vec<&str> = blocks
                .iter()
                .filter(|b| b.get("type").and_then(Value::as_str) == Some("text"))
                .filter_map(|b| b.get("text").and_then(Value::as_str))
                .collect();
            let text = text.join("\n");
            (!text.trim().is_empty()).then(|| Record::Reply(text.trim().to_string()))
        }
        _ => None,
    }
}

pub fn parse_transcript(head: &str, tail: &str) -> ConversationContext {
    let first_in_head = head.lines().filter_map(record).find_map(|r| match r {
        Record::Prompt(p) => Some(p),
        _ => None,
    });
    let mut prompts = Vec::new();
    let mut title = None;
    let mut last_reply = None;
    for r in tail.lines().filter_map(record) {
        match r {
            Record::Prompt(p) => prompts.push(p),
            Record::Title(t) => title = Some(t),
            Record::Reply(t) => last_reply = Some(t),
        }
    }
    let first_prompt = first_in_head.or_else(|| prompts.first().cloned());
    let skip = prompts.len().saturating_sub(RECENT_COUNT);
    let recent_prompts: Vec<String> =
        prompts.into_iter().skip(skip).filter(|p| Some(p) != first_prompt.as_ref()).collect();
    let stage = if first_prompt.is_some() { Stage::FollowUp } else { Stage::Start };
    ConversationContext { stage, title, project: None, first_prompt, recent_prompts, last_reply }.capped()
}

pub fn slug(cwd: &Path) -> String {
    cwd.to_string_lossy().chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '-' }).collect()
}

fn valid_session_id(id: &str) -> bool {
    !id.is_empty() && id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')
}

pub fn find_transcript(projects: &Path, session_id: Option<&str>, cwd: &Path, now: SystemTime) -> Option<PathBuf> {
    if let Some(id) = session_id.filter(|id| valid_session_id(id)) {
        let file = format!("{id}.jsonl");
        let found = std::fs::read_dir(projects)
            .ok()
            .into_iter()
            .flatten()
            .flatten()
            .map(|e| e.path().join(&file))
            .find(|p| p.is_file());
        if found.is_some() {
            return found;
        }
    }
    std::fs::read_dir(projects.join(slug(cwd)))
        .ok()?
        .flatten()
        .filter(|e| e.path().extension().is_some_and(|x| x == "jsonl"))
        .filter_map(|e| Some((e.metadata().ok()?.modified().ok()?, e.path())))
        .filter(|(modified, _)| now.duration_since(*modified).map(|age| age <= FRESH).unwrap_or(true))
        .max_by_key(|(modified, _)| *modified)
        .map(|(_, p)| p)
}

fn read_transcript(path: &Path) -> Option<ConversationContext> {
    let mut f = std::fs::File::open(path).ok()?;
    let len = f.metadata().ok()?.len();
    let mut tail = Vec::new();
    if len <= TAIL_BYTES {
        f.read_to_end(&mut tail).ok()?;
        return Some(parse_transcript("", &String::from_utf8_lossy(&tail)));
    }
    let mut head = Vec::new();
    (&mut f).take(HEAD_BYTES).read_to_end(&mut head).ok()?;
    f.seek(SeekFrom::Start(len - TAIL_BYTES)).ok()?;
    f.read_to_end(&mut tail).ok()?;
    Some(parse_transcript(&String::from_utf8_lossy(&head), &String::from_utf8_lossy(&tail)))
}

fn dependency_names(manifest: &Path) -> Vec<String> {
    let Ok(text) = std::fs::read_to_string(manifest) else { return Vec::new() };
    let mut names: Vec<String> = match manifest.file_name().and_then(|n| n.to_str()) {
        Some("Cargo.toml") => text
            .parse::<toml::Table>()
            .ok()
            .and_then(|t| t.get("dependencies").and_then(|d| d.as_table()).map(|d| d.keys().cloned().collect()))
            .unwrap_or_default(),
        Some("package.json") => serde_json::from_str::<Value>(&text)
            .ok()
            .map(|v| {
                ["dependencies", "devDependencies"]
                    .iter()
                    .filter_map(|k| v.get(k).and_then(Value::as_object))
                    .flat_map(|o| o.keys().cloned())
                    .collect()
            })
            .unwrap_or_default(),
        _ => Vec::new(),
    };
    names.truncate(DEPS_PER_MANIFEST);
    names
}

fn manifests_in(dir: &Path) -> Vec<PathBuf> {
    let mut found: Vec<PathBuf> = MANIFESTS.iter().map(|m| dir.join(m)).filter(|p| p.is_file()).collect();
    if let Ok(entries) = std::fs::read_dir(dir) {
        let mut csproj: Vec<PathBuf> =
            entries.flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|x| x == "csproj")).collect();
        csproj.sort();
        found.extend(csproj);
    }
    found
}

pub fn project_summary(dir: &Path) -> Option<String> {
    let name = dir.file_name()?.to_string_lossy().to_string();
    let mut dirs = vec![dir.to_path_buf()];
    if let Ok(entries) = std::fs::read_dir(dir) {
        let mut subs: Vec<PathBuf> = entries
            .flatten()
            .filter(|e| e.file_type().is_ok_and(|t| t.is_dir()))
            .filter(|e| {
                let n = e.file_name().to_string_lossy().to_string();
                !n.starts_with('.') && !SKIPPED_DIRS.contains(&n.as_str())
            })
            .map(|e| e.path())
            .collect();
        subs.sort();
        subs.truncate(20);
        dirs.extend(subs);
    }
    let mut parts = Vec::new();
    for d in dirs {
        for m in manifests_in(&d) {
            let rel = m.strip_prefix(dir).unwrap_or(&m).to_string_lossy().replace('\\', "/");
            let deps = dependency_names(&m);
            parts.push(if deps.is_empty() { rel } else { format!("{rel} ({})", deps.join(", ")) });
        }
    }
    Some(if parts.is_empty() { name } else { format!("{name}; {}", parts.join(", ")) })
}

pub fn last_reply_from_editor_file(text: &str) -> Option<String> {
    let (before, _) = split_reply(text);
    let reply: Vec<&str> = before.lines().filter(|l| !l.starts_with("# %%%")).collect();
    let reply = reply.join("\n");
    let reply = reply.trim();
    (!reply.is_empty()).then(|| reply.to_string())
}

/// Everything Bolt can learn locally about the Claude Code conversation that opened the editor.
pub fn for_claude_code(prompt_file: &Path) -> Option<ConversationContext> {
    let cwd = std::env::current_dir().ok()?;
    let session = std::env::var("CLAUDE_CODE_SESSION_ID").ok();
    let transcript = dirs::home_dir()
        .map(|h| h.join(".claude").join("projects"))
        .and_then(|projects| find_transcript(&projects, session.as_deref(), &cwd, SystemTime::now()));
    let mut ctx = transcript.and_then(|p| read_transcript(&p)).unwrap_or_default();
    ctx.project = project_summary(&cwd);
    if ctx.last_reply.is_none() {
        ctx.last_reply = std::fs::read_to_string(prompt_file).ok().and_then(|t| last_reply_from_editor_file(&t));
    }
    let ctx = ctx.capped();
    (!ctx.is_empty()).then_some(ctx)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::time::{Duration, SystemTime};

    fn user(text: &str) -> String {
        json!({"type": "user", "isSidechain": false, "message": {"role": "user", "content": text}}).to_string()
    }

    fn assistant_text(text: &str) -> String {
        json!({"type": "assistant", "isSidechain": false, "message": {"content": [{"type": "text", "text": text}]}}).to_string()
    }

    fn lines(ls: &[String]) -> String {
        ls.join("\n")
    }

    #[test]
    fn parses_first_recent_title_and_reply() {
        let head = lines(&[user("build a habit tracker in rust"), assistant_text("Sure.")]);
        let tail = lines(&[
            user("add streaks"),
            json!({"type": "ai-title", "aiTitle": "Habit tracker CLI", "sessionId": "x"}).to_string(),
            user("now add colours"),
            user("store data in sqlite"),
            user("write tests"),
            assistant_text("Tests are in tests/streaks.rs."),
        ]);
        let c = parse_transcript(&head, &tail);
        assert_eq!(c.stage, Stage::FollowUp);
        assert_eq!(c.title.as_deref(), Some("Habit tracker CLI"));
        assert_eq!(c.first_prompt.as_deref(), Some("build a habit tracker in rust"));
        assert_eq!(c.recent_prompts, vec!["now add colours", "store data in sqlite", "write tests"]);
        assert_eq!(c.last_reply.as_deref(), Some("Tests are in tests/streaks.rs."));
    }

    #[test]
    fn skips_meta_compact_sidechain_tool_results_and_tag_prompts() {
        let tail = lines(&[
            user("real prompt"),
            json!({"type": "user", "isMeta": true, "message": {"content": "meta"}}).to_string(),
            json!({"type": "user", "isCompactSummary": true, "message": {"content": "This session is being continued"}}).to_string(),
            json!({"type": "user", "isSidechain": true, "message": {"content": "agent prompt"}}).to_string(),
            json!({"type": "user", "message": {"content": [{"type": "tool_result", "content": "ok"}]}}).to_string(),
            user("<command-name>/clear</command-name>"),
            json!({"type": "user", "message": {"content": [{"type": "text", "text": "list prompt"}]}}).to_string(),
        ]);
        let c = parse_transcript("", &tail);
        assert_eq!(c.first_prompt.as_deref(), Some("real prompt"));
        assert_eq!(c.recent_prompts, vec!["list prompt"]);
    }

    #[test]
    fn malformed_lines_are_skipped() {
        let tail = format!("{{\"type\":\"user\",\"mess\n{}\nnot json at all\n{}", user("one"), user("two"));
        let c = parse_transcript("", &tail);
        assert_eq!(c.first_prompt.as_deref(), Some("one"));
        assert_eq!(c.recent_prompts, vec!["two"]);
    }

    #[test]
    fn caps_cut_on_char_boundaries() {
        let long = "é".repeat(999) + "😀😀😀";
        let reply = "😀".repeat(900);
        let tail = lines(&[user(&long), user(&"é".repeat(700)), assistant_text(&reply)]);
        let c = parse_transcript("", &tail);
        let block = c.to_block();
        assert!(c.first_prompt.as_ref().unwrap().chars().count() <= FIRST_PROMPT_CAP + 1);
        assert!(c.recent_prompts[0].chars().count() <= RECENT_PROMPT_CAP + 1);
        assert!(c.last_reply.as_ref().unwrap().chars().count() <= LAST_REPLY_CAP + 1);
        assert!(c.last_reply.as_ref().unwrap().starts_with('…'));
        assert!(block.contains("<first_prompt>"));
    }

    #[test]
    fn block_total_stays_under_cap() {
        let c = ConversationContext {
            stage: Stage::FollowUp,
            title: Some("t".repeat(500)),
            project: Some("p".repeat(900)),
            first_prompt: Some("f".repeat(1000)),
            recent_prompts: vec!["a".repeat(600), "b".repeat(600), "c".repeat(600)],
            last_reply: Some("r".repeat(800)),
        };
        let block = c.to_block();
        assert!(block.chars().count() <= BLOCK_CAP, "{}", block.chars().count());
        assert!(block.contains("ccc"), "the newest prompt is kept");
        assert!(block.ends_with("</conversation>"));
    }

    #[test]
    fn block_layout() {
        let c = ConversationContext {
            stage: Stage::FollowUp,
            title: Some("Bolt".into()),
            project: None,
            first_prompt: Some("start".into()),
            recent_prompts: vec!["next".into()],
            last_reply: None,
        };
        assert_eq!(
            c.to_block(),
            "<conversation stage=\"follow_up\">\n<title>Bolt</title>\n<first_prompt>start</first_prompt>\n<recent_prompts>\n<prompt>next</prompt>\n</recent_prompts>\n</conversation>"
        );
    }

    #[test]
    fn empty_transcript_is_start_with_no_block() {
        let c = parse_transcript("", "");
        assert_eq!(c.stage, Stage::Start);
        assert!(c.is_empty());
        assert_eq!(c.to_block(), "");
    }

    #[test]
    fn first_prompt_not_repeated_in_recent() {
        let c = parse_transcript("", &lines(&[user("only one")]));
        assert_eq!(c.first_prompt.as_deref(), Some("only one"));
        assert!(c.recent_prompts.is_empty());
    }

    #[test]
    fn label_prefers_title_and_is_cut() {
        let mut c = ConversationContext { first_prompt: Some("x".repeat(100)), ..Default::default() };
        assert_eq!(c.label().chars().count(), 61);
        c.title = Some("Short title".into());
        assert_eq!(c.label(), "Short title");
    }

    #[test]
    fn slug_matches_claude_code() {
        assert_eq!(
            slug(Path::new(r"C:\Users\DELL 5420\Desktop\shelfsense")),
            "C--Users-DELL-5420-Desktop-shelfsense"
        );
    }

    fn temp(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("bolt-ctx-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    fn touch(p: &Path, age: Duration) {
        std::fs::write(p, "{}").unwrap();
        let f = std::fs::File::options().write(true).open(p).unwrap();
        f.set_modified(SystemTime::now() - age).unwrap();
    }

    #[test]
    fn find_prefers_session_id_then_newest_recent() {
        let root = temp("find");
        let cwd = Path::new(r"C:\work\app");
        let own = root.join(slug(cwd));
        let other = root.join("C--elsewhere");
        std::fs::create_dir_all(&own).unwrap();
        std::fs::create_dir_all(&other).unwrap();
        touch(&other.join("abc-123.jsonl"), Duration::from_secs(3600));
        touch(&own.join("old.jsonl"), Duration::from_secs(120));
        touch(&own.join("new.jsonl"), Duration::from_secs(5));
        let now = SystemTime::now();
        assert_eq!(find_transcript(&root, Some("abc-123"), cwd, now), Some(other.join("abc-123.jsonl")));
        assert_eq!(find_transcript(&root, None, cwd, now), Some(own.join("new.jsonl")));
        assert_eq!(find_transcript(&root, Some("missing"), cwd, now), Some(own.join("new.jsonl")));
        assert_eq!(find_transcript(&root, Some("../escape"), cwd, now), Some(own.join("new.jsonl")));
    }

    #[test]
    fn find_ignores_stale_files() {
        let root = temp("stale");
        let cwd = Path::new(r"C:\work\stale");
        let own = root.join(slug(cwd));
        std::fs::create_dir_all(&own).unwrap();
        touch(&own.join("s.jsonl"), Duration::from_secs(11 * 60));
        assert_eq!(find_transcript(&root, None, cwd, SystemTime::now()), None);
    }

    #[test]
    fn project_summary_lists_manifests_and_deps() {
        let d = temp("proj");
        std::fs::create_dir_all(d.join("src-tauri")).unwrap();
        std::fs::create_dir_all(d.join("node_modules/x")).unwrap();
        std::fs::write(d.join("node_modules/x/package.json"), "{}").unwrap();
        let deps: String = (0..20).map(|i| format!("dep{i:02} = \"1\"\n")).collect();
        std::fs::write(d.join("src-tauri/Cargo.toml"), format!("[package]\nname=\"a\"\n[dependencies]\n{deps}")).unwrap();
        std::fs::write(d.join("package.json"), r#"{"dependencies":{"react":"1"},"devDependencies":{"vite":"1"}}"#).unwrap();
        let s = project_summary(&d).unwrap();
        let name = d.file_name().unwrap().to_string_lossy().to_string();
        assert!(s.starts_with(&format!("{name}; ")), "{s}");
        assert!(s.contains("package.json (react, vite)"), "{s}");
        assert!(s.contains("src-tauri/Cargo.toml (dep00"), "{s}");
        assert!(s.contains("dep14") && !s.contains("dep15"), "{s}");
        assert!(!s.contains("node_modules"), "{s}");
    }

    #[test]
    fn editor_file_last_response_extracted() {
        let file = "# %%% Claude's last response (for reference; removed on save) %%%\nDone, tests pass.\n# %%% Write your reply below this line %%%\nnext prompt";
        assert_eq!(last_reply_from_editor_file(file).as_deref(), Some("Done, tests pass."));
        assert_eq!(last_reply_from_editor_file("just a prompt"), None);
    }
}
