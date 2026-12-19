use crate::contract::Sections;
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

pub fn render(sections: &Sections, fmt: OutputFormat, working_rules: bool) -> String {
    let mut parts: Vec<Part> = Vec::new();
    push_text(&mut parts, "task", "Task", Some(&sections.task));
    push_text(&mut parts, "context", "Context", sections.context.as_ref());
    push_list(&mut parts, "requirements", "Requirements", &sections.requirements);
    push_list(&mut parts, "constraints", "Constraints", &sections.constraints);
    push_text(&mut parts, "output_format", "Output format", sections.output_format.as_ref());
    push_text(&mut parts, "examples", "Examples", sections.examples.as_ref());
    if !sections.ask_first.is_empty() {
        parts.push((
            "ask_first",
            "Ask me first",
            format!("Before you start, ask me about:\n{}", bullets(&sections.ask_first)),
        ));
    }
    if working_rules {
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
}
