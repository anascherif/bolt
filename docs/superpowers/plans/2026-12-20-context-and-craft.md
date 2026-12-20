# Conversation Context and Expert Prompts Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Bolt rewrites prompts with expert structure (never invented facts) and uses a short local digest of the conversation, so follow-ups are not treated as new tasks.

**Architecture:**
- The output contract gains craft sections (role, goal, autonomy, workflow, quality bar, completion), which the renderer lays out.
- A new `context` module builds a `ConversationContext` from a Claude Code transcript and the project's manifests.
- A new `history` module builds the same context from Bolt's own record of kept prompts.
- The enhancer redacts the context, sends it as a `<conversation>` block, keys the cache on it and checks `from_context` quotes against it.
- The popup shows a "Follow-up to" chip that re-runs the rewrite without context.

**Tech Stack:** Rust (Tauri 2, serde, tokio, wiremock), plain JS popup with node tests, Groq gpt-oss-120b.

**Spec:** `docs/specs/2026-12-20-context-and-craft-design.md`

## Global Constraints

- Never invent facts: technologies, features, design choices, numbers, audiences, names come only from the prompt, the answers or the context.
- Context caps: whole block 4,000 chars; first prompt 1,000; each of the last 3 prompts 600; last reply 800 (its end). Cut, never summarise.
- Transcript reads: the head for the first prompt, the last 2 MB for everything else.
- History: `%APPDATA%\bolt\history.jsonl` (config dir), at most 200 entries, runs broken by gaps over 45 minutes, same exe and title.
- Any context failure means no context, never an error.
- Config keys `use_context = true` and `keep_history = true`. `PROMPT_VERSION = "v4"`.
- Commit messages: no AI, Claude or Anthropic attribution. Comments only for the why.

## Review Focus

1. A transcript line that is malformed, or a record shape that is unknown → skipped, and context still builds from the other lines.
2. A secret in an earlier prompt in the context → redacted before sending and restored in the output.
3. Multi-byte text at a cap boundary (é, emoji) → the cut lands on a char boundary, with no panic.
4. A transcript file that is shorter than the 2 MB tail, or empty → it works or gives no context.
5. The same prompt with and without context → two different cache entries.

---

### Task 1: Contract and renderer for craft sections

**Files:** Modify `src-tauri/src/contract.rs`, `src-tauri/src/render.rs`, `src-tauri/src/enhance.rs` (working-rules condition).

**Interfaces:**
- Produces:
  - `Sections` gains `role: Option<String>`, `goal: Option<String>`, `autonomy: Option<String>`, `workflow: Vec<String>`, `quality_bar: Vec<String>`, `completion: Option<String>`, all `#[serde(default)]`.
  - `ChangeKind::FromContext`.
  - `render(sections, fmt, working_rules)` keeps its signature. It adds working rules only when `working_rules && sections.workflow.is_empty() && sections.completion.is_none()`.

- [ ] Tests (render.rs):
  - `craft_sections_render_in_order`: XML tag order is role, task, goal, context, requirements, constraints, autonomy, workflow, quality_bar, output_format, examples, completion, ask_first.
  - `markdown_titles_for_craft`: Markdown mode gives `## Role`, `## Goal`, `## Freedom`, `## Workflow`, `## Quality bar`, `## When done`.
  - `working_rules_skipped_when_model_gave_workflow`.
- [ ] Test (contract.rs): `old_reply_without_craft_fields_parses`, which parses the v3 JSON shape.
- [ ] Test: `from_context_kind_parses`.
- [ ] Run `cargo test --lib render contract`. Expected: FAIL to compile.
- [ ] Implement. Update every `Sections { .. }` literal in the tests with `..Default::default()` (derive `Default` on `Sections`).
- [ ] Run `cargo test --lib`. Expected: all pass.
- [ ] Commit `feat: craft sections in the output contract and renderer`.

### Task 2: Context from a Claude Code transcript

**Files:** Create `src-tauri/src/context.rs` (register in `lib.rs`).

**Interfaces:**
- Produces:
  - `enum Stage { Start, FollowUp }`
  - `struct ConversationContext { stage, title: Option<String>, project: Option<String>, first_prompt: Option<String>, recent_prompts: Vec<String>, last_reply: Option<String> }`
  - `fn to_block(&self) -> String`: the `<conversation stage=...>` block from the spec, with caps applied and empty parts left out.
  - `fn label(&self) -> String`: the title, else the first prompt, cut to 60 chars.
  - `fn is_empty(&self) -> bool`.
  - `fn parse_transcript(head: &str, tail: &str) -> ConversationContext`, which is pure.
  - `fn slug(cwd: &Path) -> String`.
  - `fn find_transcript(projects: &Path, session_id: Option<&str>, cwd: &Path, now: SystemTime) -> Option<PathBuf>`.
  - `fn project_summary(dir: &Path) -> Option<String>`.
  - `fn last_reply_from_editor_file(text: &str) -> Option<String>`.
  - `fn for_claude_code(prompt_file: &Path) -> Option<ConversationContext>`, which reads the env, `~/.claude/projects`, the cwd and the prompt file.
- Rules for a user prompt record:
  - `type=="user"`, not `isMeta`, not `isCompactSummary`, not `isSidechain`.
  - The content is a string not starting with `<`, or a list of only `text` blocks.
- `last_reply` is the text blocks of the last non-sidechain `assistant` record.
- `title` is the last `ai-title.aiTitle`.
- `stage` is `FollowUp` when at least one prompt was found, else `Start`.
- Do not count the prompt being enhanced: when the newest found prompt equals the current text, drop it. The caller passes the current text.

- [ ] Tests:
  - `parses_first_recent_title_and_reply`, using a hand-built head and tail.
  - `skips_meta_compact_sidechain_and_tag_prompts`.
  - `malformed_lines_are_skipped`.
  - `caps_cut_on_char_boundaries`: é and emoji at the boundary.
  - `block_total_stays_under_4000`.
  - `empty_transcript_is_start_with_no_block`.
  - `slug_matches_claude_code`: `C:\Users\DELL 5420\Desktop\shelfsense` gives `C--Users-DELL-5420-Desktop-shelfsense`.
  - `find_prefers_session_id_then_newest_recent`, using a temp dir and file mtimes.
  - `find_ignores_stale_files`: older than 10 minutes.
  - `project_summary_lists_manifests_and_deps`: Cargo.toml and package.json in a temp dir, 15 deps at most.
  - `editor_file_last_response_extracted`.
- [ ] Run `cargo test --lib context`. Expected: FAIL. Then implement, and expect PASS.
- [ ] Commit `feat: conversation context from Claude Code transcripts`.

### Task 3: Bolt's own history for other apps

**Files:** Create `src-tauri/src/history.rs`.

**Interfaces:**
- Consumes: `ConversationContext`, `Stage` from Task 2.
- Produces:
  - `struct Entry { exe, title, at: u64 (unix secs), text }`
  - `struct History { path, entries }`
  - `History::load(path) -> History`, where a missing or bad line is skipped.
  - `fn push(&mut self, e: Entry)`, which caps at 200 and rewrites the file.
  - `fn context_for(&self, exe, title, now: u64) -> Option<ConversationContext>`: the current run with gaps of 45 minutes or less, the first prompt plus the last 3, stage `FollowUp`.
- [ ] Tests:
  - `run_breaks_on_45_minute_gap`
  - `other_title_or_exe_not_used`
  - `capped_at_200`
  - `survives_reload`
  - `bad_lines_skipped`
  - `no_entries_gives_none`
- [ ] Run `cargo test --lib history`. Expected: FAIL, then PASS.
- [ ] Commit `feat: history of kept prompts for follow-up context`.

### Task 4: Enhancer sends and checks context

**Files:** Modify `src-tauri/src/enhance.rs`, `src-tauri/src/contract.rs` (`verify_sources`), `src-tauri/src/cache.rs` (no signature change: context goes into the message text that is already hashed).

**Interfaces:**
- Consumes: `ConversationContext::to_block`, `label`.
- Produces:
  - `EnhanceInput { original, answers, context: Option<ConversationContext> }`
  - `EnhanceOutcome::Result` gains `context_label: Option<String>`.
  - `verify_sources(resp, original, answers, context_text: Option<&str>)`: a `FromContext` change is checked against the context only, with reason `"not in the conversation"`.
  - `PROMPT_VERSION = "v4"`.
- [ ] Tests:
  - `context_block_sent_after_prompt`
  - `secret_in_context_redacted_and_restored`
  - `cache_key_differs_with_context`
  - `from_context_quote_checked_against_context`
  - `context_label_in_result`
  - `no_context_means_no_block`
- [ ] Run `cargo test --lib enhance`. Expected: FAIL, then PASS. Fix the other callers (`eval.rs`, `app.rs`) with `context: None`.
- [ ] Commit `feat: send the conversation digest with the prompt`.

### Task 5: App wiring, config and the popup chip

**Files:** Modify:
- `src-tauri/src/config.rs`: `use_context`, `keep_history`
- `src-tauri/src/app.rs`: Session context, start_session, keep, command `drop_context`
- `src-tauri/src/session.rs` if the Session type lives there
- `ui/popup.js`, `ui/popup.css`, `ui/popup.html`, `ui/format.js`
- `tests/ui/format.test.cjs`

**Interfaces:**
- Consumes: `context::for_claude_code`, `History::context_for`, `History::push`, `EnhanceInput.context`.
- Produces:
  - Tauri command `drop_context(session: Option<u64>)`. It clears the session's context and re-runs the rewrite with the stored answers (none) for the current session only.
  - JS `contextChip(label)` in format.js. It returns `"Follow-up to: " + label`, or `null` for an empty label.
- Session gets `context: Option<ConversationContext>`, built in start_session when `config.use_context`:
  - `Target::File`: `for_claude_code(path)`, run in `spawn_blocking`.
  - `Target::Window`: `history.context_for(exe, title, now)`.
- `keep`: on success with `Target::Window` and `config.keep_history`, push an Entry of the kept text.
- `AppState` holds `history: Mutex<History>`, loaded from `config_dir().join("history.jsonl")`.
- [ ] Tests:
  - Rust: `config_defaults_turn_context_on`, `old_config_without_keys_loads`.
  - node: `contextChip` cases, with a cut label and an empty label.
- [ ] Run `cargo test` and `node tests/ui/format.test.cjs`. Expected: FAIL, then PASS.
- [ ] Popup: the chip line sits above "What changed" in both themes, with a "Remove" button bound to `drop_context`. Check it in the preview (Playwright) for both themes.
- [ ] Commit `feat: follow-up chip and context wiring`.

### Task 6: System prompt v4 and eval

**Files:**
- Create `prompts/enhancer.v4.md`, and point `SYSTEM_PROMPT` at it.
- Modify `prompts/eval/cases.json` and `src-tauri/src/bin/eval.rs` (optional `context` field per case, plus `must_have_sections` and `max_chars` checks).

**Interfaces:**
- Case gains:
  - `context: Option<{title, first_prompt, recent_prompts, last_reply, project}>`
  - `must_have_sections: Vec<String>` (XML tag names)
  - `forbid_sections: Vec<String>`
  - `max_chars: Option<usize>`
- [ ] Write v4. It covers:
  - the facts/craft split
  - the three ways a gap can go
  - sizing to the task
  - how to use the conversation block (`from_context`, no start-of-task questions on follow-up)
  - the new JSON fields
  - 4 examples: a small fix, an open build task, a follow-up with context, answers given
- [ ] Eval edits:
  - The bakery ban list loses "responsive" and "mobile".
  - Build cases require `role` and `completion`.
  - Add `small_fix_stays_small` (`forbid_sections` workflow and quality_bar, `max_chars` 900).
  - Add `follow_up_no_stack_questions`: a context with a Tauri project, the prompt "add a dark mode toggle", expect a result, `forbidden` ["which framework", "what stack"].
  - Add `gardening_site_open_task`, with the full sections required.
- [ ] Run the eval live against Groq (spends quota) and record the results and token use in `docs/eval-results.md`. Expected: all cases pass. Iterate on the prompt wording only.
- [ ] Commit `feat: system prompt v4 with expert structure`.

### Task 7: Live checks, docs, install

- [ ] Build the NSIS installer, install it silently, and restart Bolt (the one started from the earlier session's install).
- [ ] Live in Claude Code, with my own terminal window and a test project dir:
  - Check whether `CLAUDE_CODE_SESSION_ID` reaches `bolt --edit`, by logging presence only.
  - Check that a follow-up prompt gets the chip and no stack questions.
- [ ] Live in BoltTarget twice in a row: the second shows the chip, and Remove re-runs without it.
- [ ] README: craft, context, what is sent, config keys. Update `docs/manual-test-2026-12-19.md` with a new section.
- [ ] Commit `docs: context and expert prompts`.
