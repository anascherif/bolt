use crate::contract::Sections;
use regex::Regex;
use std::sync::LazyLock;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum OutputFormat {
    Xml,
    Markdown,
}

pub const WORKING_RULES: [&str; 3] = [
    "Ask me before assuming anything not stated here.",
    "List your assumptions before you start.",
    "Verify the result before saying it is done.",
];

fn bullets<S: AsRef<str>>(items: &[S]) -> String {
    items.iter().map(|i| format!("- {}", i.as_ref())).collect::<Vec<_>>().join("\n")
}

type Part = (&'static str, &'static str, String);

fn push_text(parts: &mut Vec<Part>, tag: &'static str, title: &'static str, body: Option<&String>) {
    if let Some(b) = body.filter(|b| !b.trim().is_empty()) {
        parts.push((tag, title, b.clone()));
    }
}

fn push_list(parts: &mut Vec<Part>, tag: &'static str, title: &'static str, items: &[String]) {
    if !items.is_empty() {
        parts.push((tag, title, bullets(items)));
    }
}

static SUGGESTION: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?i)\s*\((?:e\.g\.|eg\.|for example|such as)[^()]*\)").expect("valid suggestion pattern"));

fn without_suggestion(s: &str) -> String {
    SUGGESTION.replace_all(s, "").into_owned()
}

/// The model keeps naming candidate tools and choices in the sections it adds, which steers the
/// assistant towards choices the person never made. The person's own sections are left alone.
pub fn strip_suggestions(mut s: Sections) -> Sections {
    let one = |o: Option<String>| o.map(|t| without_suggestion(&t));
    let many = |v: Vec<String>| v.iter().map(|t| without_suggestion(t)).collect();
    s.role = one(s.role);
    s.goal = one(s.goal);
    s.autonomy = one(s.autonomy);
    s.completion = one(s.completion);
    s.workflow = many(s.workflow);
    s.quality_bar = many(s.quality_bar);
    s
}

// The model's own workflow or finish line already covers what the fixed rules say.
pub fn adds_working_rules(sections: &Sections, working_rules: bool) -> bool {
    working_rules && sections.workflow.is_empty() && sections.completion.is_none()
}

pub fn render(sections: &Sections, fmt: OutputFormat, working_rules: bool) -> String {
    let mut parts: Vec<Part> = Vec::new();
    push_text(&mut parts, "role", "Role", sections.role.as_ref());
    push_text(&mut parts, "task", "Task", Some(&sections.task));
    push_text(&mut parts, "goal", "Goal", sections.goal.as_ref());
    push_text(&mut parts, "context", "Context", sections.context.as_ref());
    push_list(&mut parts, "requirements", "Requirements", &sections.requirements);
    push_list(&mut parts, "constraints", "Constraints", &sections.constraints);
    push_text(&mut parts, "autonomy", "Freedom", sections.autonomy.as_ref());
    push_list(&mut parts, "workflow", "Workflow", &sections.workflow);
    push_list(&mut parts, "quality_bar", "Quality bar", &sections.quality_bar);
    push_text(&mut parts, "output_format", "Output format", sections.output_format.as_ref());
    push_text(&mut parts, "examples", "Examples", sections.examples.as_ref());
    push_text(&mut parts, "completion", "When done", sections.completion.as_ref());
    if !sections.ask_first.is_empty() {
        parts.push((
            "ask_first",
            "Ask me first",
            format!("Before you start, ask me about:\n{}", bullets(&sections.ask_first)),
        ));
    }
    if adds_working_rules(sections, working_rules) {
        parts.push(("working_rules", "Working rules", bullets(&WORKING_RULES)));
    }
    parts
        .into_iter()
        .map(|(tag, title, body)| match fmt {
            OutputFormat::Xml => format!("<{tag}>\n{body}\n</{tag}>"),
            OutputFormat::Markdown => format!("## {title}\n{body}"),
        })
        .collect::<Vec<_>>()
        .join("\n\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn s() -> Sections {
        Sections {
            task: "Fix the bug in src/auth/login.rs.".into(),
            context: None,
            requirements: vec!["Run cargo test after fixing the bug.".into()],
            constraints: vec!["Do not touch other files.".into()],
            output_format: None,
            examples: None,
            ask_first: vec![],
            ..Default::default()
        }
    }

    #[test]
    fn xml_basic() {
        assert_eq!(
            render(&s(), OutputFormat::Xml, false),
            "<task>\nFix the bug in src/auth/login.rs.\n</task>\n\n<requirements>\n- Run cargo test after fixing the bug.\n</requirements>\n\n<constraints>\n- Do not touch other files.\n</constraints>"
        );
    }

    #[test]
    fn markdown_basic() {
        assert!(render(&s(), OutputFormat::Markdown, false)
            .starts_with("## Task\nFix the bug in src/auth/login.rs.\n\n## Requirements\n- Run cargo test"));
    }

    #[test]
    fn working_rules_appended_last() {
        let out = render(&s(), OutputFormat::Xml, true);
        assert!(out.ends_with("<working_rules>\n- Ask me before assuming anything not stated here.\n- List your assumptions before you start.\n- Verify the result before saying it is done.\n</working_rules>"));
    }

    #[test]
    fn ask_first_rendered() {
        let mut x = s();
        x.ask_first = vec!["Where should it run?".into()];
        assert!(render(&x, OutputFormat::Xml, false)
            .contains("<ask_first>\nBefore you start, ask me about:\n- Where should it run?\n</ask_first>"));
    }

    #[test]
    fn code_characters_untouched() {
        let mut x = s();
        x.task = "Change `a < b` to `a <= b` in <Foo/>".into();
        assert!(render(&x, OutputFormat::Xml, false).contains("Change `a < b` to `a <= b` in <Foo/>"));
    }

    fn craft() -> Sections {
        Sections {
            role: Some("R".into()),
            goal: Some("G".into()),
            context: Some("C".into()),
            autonomy: Some("A".into()),
            workflow: vec!["W".into()],
            quality_bar: vec!["Q".into()],
            output_format: Some("O".into()),
            examples: Some("E".into()),
            completion: Some("D".into()),
            ask_first: vec!["K".into()],
            ..s()
        }
    }

    #[test]
    fn craft_sections_render_in_order() {
        let out = render(&craft(), OutputFormat::Xml, false);
        let order = [
            "<role>", "<task>", "<goal>", "<context>", "<requirements>", "<constraints>", "<autonomy>", "<workflow>",
            "<quality_bar>", "<output_format>", "<examples>", "<completion>", "<ask_first>",
        ];
        let at: Vec<usize> = order.iter().map(|t| out.find(t).unwrap_or_else(|| panic!("{t} missing"))).collect();
        assert!(at.windows(2).all(|w| w[0] < w[1]), "{out}");
    }

    #[test]
    fn markdown_titles_for_craft() {
        let out = render(&craft(), OutputFormat::Markdown, false);
        for title in ["## Role\n", "## Goal\n", "## Freedom\n", "## Workflow\n", "## Quality bar\n", "## When done\n"] {
            assert!(out.contains(title), "{title} missing in {out}");
        }
    }

    #[test]
    fn working_rules_skipped_when_model_gave_workflow() {
        assert!(!render(&craft(), OutputFormat::Xml, true).contains("<working_rules>"));
        let mut only_done = s();
        only_done.completion = Some("D".into());
        assert!(!render(&only_done, OutputFormat::Xml, true).contains("<working_rules>"));
    }

    #[test]
    fn suggestions_removed_from_added_sections_only() {
        let mut x = s();
        x.autonomy = Some("You decide the caching strategy (e.g., Workbox or a Vite plugin) and the assets.".into());
        x.workflow = vec!["Create a toggle (for example a switch) bound to the store.".into()];
        x.quality_bar = vec!["Charts use accessible contrast (such as 4.5:1).".into()];
        x.requirements = vec!["Support exports (e.g., CSV)".into()];
        let out = strip_suggestions(x);
        assert_eq!(out.autonomy.as_deref(), Some("You decide the caching strategy and the assets."));
        assert_eq!(out.workflow, vec!["Create a toggle bound to the store."]);
        assert_eq!(out.quality_bar, vec!["Charts use accessible contrast."]);
        assert_eq!(out.requirements, vec!["Support exports (e.g., CSV)"]);
    }
}
