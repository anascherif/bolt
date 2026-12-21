use crate::context::{ConversationContext, Stage};
use crate::redact::redact;
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

const CAPACITY: usize = 200;
const RUN_GAP_SECS: u64 = 45 * 60;
const RECENT_COUNT: usize = 3;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Entry {
    pub exe: String,
    pub title: String,
    pub at: u64,
    pub text: String,
}

/// Prompts the person kept, per window, so a follow-up in a chat app knows what came before.
pub struct History {
    path: PathBuf,
    entries: Vec<Entry>,
}

// The kept text has its secrets restored; the file on disk must not hold them.
fn squash(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn scrub(text: &str) -> String {
    let r = redact(text);
    (1..=r.count()).fold(r.text.clone(), |s, i| s.replace(&format!("[[SECRET_{i}]]"), "[secret removed]"))
}

impl History {
    pub fn load(path: PathBuf) -> Self {
        let entries = std::fs::read_to_string(&path)
            .map(|t| t.lines().filter_map(|l| serde_json::from_str(l).ok()).collect())
            .unwrap_or_default();
        Self { path, entries }
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    pub fn push(&mut self, e: Entry) {
        self.entries.push(Entry { text: scrub(&e.text), ..e });
        let over = self.entries.len().saturating_sub(CAPACITY);
        self.entries.drain(..over);
        let body: String =
            self.entries.iter().filter_map(|e| serde_json::to_string(e).ok()).map(|l| l + "\n").collect();
        if let Some(dir) = self.path.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        let _ = std::fs::write(&self.path, body);
    }

    // `current` is left out so a kept prompt enhanced again is not given as its own context.
    pub fn context_for(&self, exe: &str, title: &str, now: u64, current: &str) -> Option<ConversationContext> {
        let current = squash(&scrub(current));
        let same: Vec<&Entry> = self
            .entries
            .iter()
            .filter(|e| e.exe.eq_ignore_ascii_case(exe) && e.title == title && squash(&e.text) != current)
            .collect();
        let newest = same.last()?;
        if now.saturating_sub(newest.at) > RUN_GAP_SECS {
            return None;
        }
        let mut start = same.len() - 1;
        while start > 0 && same[start].at.saturating_sub(same[start - 1].at) <= RUN_GAP_SECS {
            start -= 1;
        }
        let run = &same[start..];
        let later = &run[1..];
        let recent = later[later.len().saturating_sub(RECENT_COUNT)..].iter().map(|e| e.text.clone()).collect();
        let ctx = ConversationContext {
            stage: Stage::FollowUp,
            first_prompt: Some(run[0].text.clone()),
            recent_prompts: recent,
            ..Default::default()
        };
        Some(ctx.capped())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::context::Stage;

    const MIN: u64 = 60;

    fn temp(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("bolt-hist-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        d.join("history.jsonl")
    }

    fn entry(exe: &str, title: &str, at: u64, text: &str) -> Entry {
        Entry { exe: exe.into(), title: title.into(), at, text: text.into() }
    }

    #[test]
    fn run_breaks_on_45_minute_gap() {
        let mut h = History::load(temp("gap"));
        h.push(entry("claude.exe", "Claude", 0, "old task"));
        h.push(entry("claude.exe", "Claude", 46 * MIN, "start of new task"));
        h.push(entry("claude.exe", "Claude", 50 * MIN, "second"));
        h.push(entry("claude.exe", "Claude", 60 * MIN, "third"));
        let c = h.context_for("Claude.exe", "Claude", 70 * MIN, "").unwrap();
        assert_eq!(c.stage, Stage::FollowUp);
        assert_eq!(c.first_prompt.as_deref(), Some("start of new task"));
        assert_eq!(c.recent_prompts, vec!["second", "third"]);
    }

    #[test]
    fn stale_run_gives_none() {
        let mut h = History::load(temp("stale"));
        h.push(entry("claude.exe", "Claude", 0, "x"));
        assert!(h.context_for("claude.exe", "Claude", 46 * MIN, "").is_none());
    }

    #[test]
    fn keeps_last_three_after_the_first() {
        let mut h = History::load(temp("three"));
        for (i, t) in ["a", "b", "c", "d", "e"].iter().enumerate() {
            h.push(entry("chrome.exe", "Chat", i as u64 * MIN, t));
        }
        let c = h.context_for("chrome.exe", "Chat", 5 * MIN, "").unwrap();
        assert_eq!(c.first_prompt.as_deref(), Some("a"));
        assert_eq!(c.recent_prompts, vec!["c", "d", "e"]);
    }

    #[test]
    fn other_title_or_exe_not_used() {
        let mut h = History::load(temp("other"));
        h.push(entry("chrome.exe", "Gardening site - Claude", 0, "x"));
        h.push(entry("msedge.exe", "Bakery - Claude", MIN, "y"));
        assert!(h.context_for("chrome.exe", "Bakery - Claude", 2 * MIN, "").is_none());
        assert!(h.context_for("claude.exe", "Gardening site - Claude", 2 * MIN, "").is_none());
    }

    #[test]
    fn capped_at_200() {
        let path = temp("cap");
        let mut h = History::load(path.clone());
        for i in 0..205 {
            h.push(entry("a.exe", "t", i, &format!("p{i}")));
        }
        let again = History::load(path);
        assert_eq!(again.len(), 200);
        assert_eq!(again.context_for("a.exe", "t", 204, "").unwrap().first_prompt.as_deref(), Some("p5"));
    }

    #[test]
    fn survives_reload() {
        let path = temp("reload");
        History::load(path.clone()).push(entry("a.exe", "t", 0, "kept"));
        let c = History::load(path).context_for("a.exe", "t", MIN, "").unwrap();
        assert_eq!(c.first_prompt.as_deref(), Some("kept"));
    }

    #[test]
    fn bad_lines_skipped() {
        let path = temp("bad");
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        let good = serde_json::to_string(&entry("a.exe", "t", 0, "ok")).unwrap();
        std::fs::write(&path, format!("garbage\n{good}\n{{\"exe\":1}}\n")).unwrap();
        let h = History::load(path);
        assert_eq!(h.len(), 1);
    }

    #[test]
    fn secrets_are_not_stored() {
        let path = temp("secret");
        History::load(path.clone()).push(entry("a.exe", "t", 0, "use sk-or-v1-abc123def456ghi789jkl now"));
        let raw = std::fs::read_to_string(&path).unwrap();
        assert!(!raw.contains("sk-or-v1"), "{raw}");
        assert!(raw.contains("[secret removed]"), "{raw}");
    }

    #[test]
    fn no_entries_gives_none() {
        assert!(History::load(temp("none")).context_for("a.exe", "t", 0, "").is_none());
    }

    #[test]
    fn prompt_enhanced_again_is_not_its_own_context() {
        let mut h = History::load(temp("again"));
        h.push(entry("claude.exe", "Claude", 0, "add a blog page"));
        assert!(h.context_for("claude.exe", "Claude", MIN, "  add a blog\npage ").is_none());
    }

    #[test]
    fn earlier_prompts_stay_when_the_last_one_is_enhanced_again() {
        let mut h = History::load(temp("again2"));
        h.push(entry("claude.exe", "Claude", 0, "build a gardening site"));
        h.push(entry("claude.exe", "Claude", MIN, "add a blog page"));
        let c = h.context_for("claude.exe", "Claude", 2 * MIN, "add a blog page").unwrap();
        assert_eq!(c.first_prompt.as_deref(), Some("build a gardening site"));
        assert!(c.recent_prompts.is_empty());
    }
}
