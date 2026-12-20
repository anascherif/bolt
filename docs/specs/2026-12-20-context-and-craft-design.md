# Conversation context and expert prompts

Date: 2026-12-20. Builds on [2026-12-19-prompt-enhancer-design.md](2026-12-19-prompt-enhancer-design.md).

## Why

Two complaints from using Bolt:

1. In the middle of a conversation Bolt treats every prompt as a new task. It asks for the stack and other start-of-task questions that the conversation already answered.
2. The rewrite is weak. It mostly reorders the person's words. A prompt rewritten by ChatGPT ("create a website for gardening") came back with a role, a goal, a statement of how much freedom the assistant has, a workflow, a quality bar and a finish line. Bolt should write at that level.

## Goals

- Bolt knows whether a prompt starts a task or follows up on one, and what the conversation is about.
- Bolt never asks a question the conversation already answers.
- Rewrites read like the work of an expert prompt engineer: role, goal, freedom, workflow, quality bar, finish line, sized to the task.

## Non-goals

- Reading the chat history of Claude Desktop or claude.ai. Bolt cannot read those chats reliably (no file, and screen reading is fragile and reads far more than needed).
- Summarising a conversation with a second model call. It would cost a second request from an 8,000-token-a-minute free tier.

## Anti-goals (a failure even if it works)

- Bolt picks the person's stack, features, colours, numbers or audience. The person chose option A: Bolt adds expert structure, never facts.
- A one-line fix ("rename foo to bar in utils.rs") comes back as a page of role and quality bar.
- A follow-up prompt gets start-of-task scaffolding, such as "decide on a concept".
- Context is wrong and the person cannot see or remove it.
- Something in the context stops an enhancement. Any context failure means "no context", never an error.

## Approaches considered

For the quality part:

- **A. Expert structure, never facts (chosen by the person).** Bolt may add a role without naming a technology, a goal, a statement of who decides what was left open, a workflow, a general quality bar for that kind of work, and a finish line. It never chooses the stack, features, design, numbers or audience. A gap is either handed to the assistant ("choose the audience yourself and state your assumption") or turned into "ask me first".
- B. Full ChatGPT style: Bolt may also make product choices itself. Rejected by the person.

For the context part:

- **Local digest (chosen).** Bolt builds a short summary on the machine from what it can read, with no model call, and sends it with the prompt.
  - In Claude Code it reads the conversation file and the project's manifest files.
  - In other apps it reads Bolt's own record of the prompts kept earlier in the same window.
- Model summary of the whole conversation: better coverage, but it costs a second request and sends much more text away.
- Screen reading of chat apps through UI Automation: works for any app in theory, but it is fragile, slow and reads everything on screen.

## Part 1: expert prompts (system prompt v4)

### The rule, split in two

- **Facts: never invented.** Technologies, libraries, languages, platforms, features, pages, design choices, numbers, limits, deadlines, audiences, names. These come only from the prompt, the answers or the conversation context.
- **Craft: added freely.** A role described by skill, not technology ("an experienced web designer and developer"). The goal behind the task. Who decides what is open. A workflow (inspect the existing project first, build, review). A quality bar that holds for any good work of that kind (accessibility, readable copy, no placeholder text, maintainable code). What to report when done.

A generic quality expectation such as "works on small and large screens" is craft for a website, because it does not choose anything. "Use a green palette" is a fact.

### Gaps

Each gap goes one of three ways:

1. **Popup question**: only for something only the person can know, and that would change the work a lot, for example the bakery's name or whether the tracker is for one person or many. This happens only at the start of a task.
2. **Handed to the assistant**: for choices a capable expert can make, such as audience, visual direction, page structure or technical approach when nothing pins them. The prompt says so explicitly and asks for assumptions to be stated.
3. **Ask me first**: the existing `ask_first` list, for skipped popup questions.

### Size to the task

- A small, precise task (a bug fix, a rename, one function) gets a short role at most, its requirements and constraints, and a one-line finish line. No workflow, quality bar or freedom section.
- An open build task ("create a website for gardening") gets the full structure.

The system prompt says this with one example of each.

### Output contract

New optional fields in `sections`, all with `serde(default)` so old cached replies still parse:

- `role: Option<String>`
- `goal: Option<String>`
- `autonomy: Option<String>`
- `workflow: Vec<String>`
- `quality_bar: Vec<String>`
- `completion: Option<String>`

Render order (XML tags, or `##` headings in Markdown mode): role, task, goal, context, requirements, constraints, autonomy, workflow, quality_bar, output_format, examples, completion, ask_first. Rendering stays flat (one level of tags), as today.

Each craft section the model adds is reported as a change of kind `scaffolding` with a summary ("Added a role", "Added a quality bar"). These changes need no source quote and are not flagged, so "What changed" shows exactly what Bolt added.

The app's three fixed working rules become redundant with `workflow` and `completion`:
- When `working_rules` is on, a working rule is added only if the model left both `workflow` and `completion` empty.
- The config key stays.

### Eval

- The bakery case keeps its technology and design ban list. "responsive" and "mobile" move off it, because they are now an allowed quality bar.
- Build cases must contain a role and a finish line.
- New size cases: a one-line fix must not contain a workflow or quality bar, and must stay under a length limit.
- New context cases are covered in Part 2.

## Part 2: conversation context

### What gets sent

A `<conversation>` block in the user message, after `<user_prompt>`, capped at 4,000 characters (about 1,000 tokens):

```
<conversation stage="follow_up">
<title>Prompt enhancer popup redesign</title>
<project>bolt; Cargo.toml (tauri, serde, tokio, windows), package.json</project>
<first_prompt>...</first_prompt>
<recent_prompts>
<prompt>...</prompt>
</recent_prompts>
<last_reply>...</last_reply>
</conversation>
```

- `stage` is `start` when there is no earlier prompt and `follow_up` otherwise. With no context at all the block is left out, and Bolt behaves as it does today, apart from the craft changes.
- Each part has its own cap:
  - first prompt: 1,000 characters
  - each of the last 3 prompts: 600 characters
  - last reply: 800 characters, its end, which is where answers usually conclude
- Long parts are cut, never summarised.

The context goes through the same secret redaction as the prompt. A placeholder in the context gets its own number and is restored the same way.

### How the system prompt uses it

- The context is background. It is never copied into the rewrite wholesale.
- Facts from the context (the stack, file names, decisions already made) may be used in the rewrite. Each is reported as a change of kind `from_context`, with a quote that the app checks against the context text, as it already checks answers. A quote that is not found is flagged "Not in the conversation".
- With `stage="follow_up"` there are no start-of-task questions, and no "decide the concept" scaffolding. The rewrite is framed as a change to the existing work.

### Sources

**Claude Code (Ctrl+G, editor mode).**

Finding the conversation file:
1. If `CLAUDE_CODE_SESSION_ID` is set, use `~/.claude/projects/*/<id>.jsonl`.
2. Otherwise, use the newest `.jsonl` in `~/.claude/projects/<slug>/` changed in the last 10 minutes. The slug is the working directory with every character that is not a letter or digit replaced by `-`, so `C:\Users\DELL 5420\Desktop\shelfsense` becomes `C--Users-DELL-5420-Desktop-shelfsense`.
3. Which of these works is checked live, because whether the editor process receives the variable is not yet known.

What Bolt reads from the file:
- The first user prompt: read from the start of the file. It is the first `type: "user"` record whose content is a plain string not wrapped in `<...>` command tags.
- The last 3 user prompts, the newest `ai-title` and the text of the last `assistant` message: read from the last 2 MB only, because the files reach 80 MB or more.

Other sources:
- **Project:** the working directory's name, and which of these marker files exist: `Cargo.toml`, `package.json`, `pyproject.toml`, `requirements.txt`, `go.mod`, `pom.xml`, `build.gradle`, `*.csproj`, `Gemfile`, `composer.json`, `project.godot`. For `Cargo.toml` and `package.json`, up to 15 dependency names.
- **The editor file's own "Claude's last response" block**, when that Claude Code option is on: it is used as `last_reply` if the transcript gives none.

The transcript format is internal to Claude Code and undocumented. Parsing is defensive: an unknown line is skipped, and an unreadable file means no context.

**Other apps (hotkey).**
- Bolt keeps its own history in `%APPDATA%\bolt\history.jsonl`: one line per kept prompt with the app's exe, the window title, the time and the kept text. It holds at most 200 entries, oldest dropped.
- Context is the current run of kept prompts in the same exe and window title:
  - A run is broken by a gap of more than 45 minutes between two kept prompts.
  - From the run, Bolt sends its first prompt and up to 3 recent ones.
- In a browser the tab title is usually the chat's name, so this separates chats.
- Claude Desktop's window title is "Claude" for every chat (checked 2026-12-20). There, only the 45-minute gap separates conversations, so switching chats within that time gives wrong context. The chip below is how the person sees it and removes it.

### Popup

- When context was used, the result view shows one line above "What changed": "Follow-up to: <first 60 characters of the title or first prompt>" with a remove button.
- Remove re-runs the enhancement without context. It is a new request, or a cache hit if done before.
- The question view shows no chip, because follow-ups do not ask.

### Config

- `use_context = true`: off sends no context and keeps no history.
- `keep_history = true`.
- The README states what is sent:
  - the conversation title
  - up to four of your earlier prompts
  - the end of the last reply
  - the project's manifest file names and dependency names

### Cache

The cache key includes the context block, so the same prompt in two conversations is two entries. `PROMPT_VERSION` becomes `v4`, so v3 entries stop matching.

### Budget

- System prompt v4 is expected to grow from about 2,000 to about 2,800 tokens.
- With 1,000 tokens of context and a typical prompt, a request is about 4,500 tokens in and 1,500 out. That is about 1 to 2 prompts a minute on Groq's free tier, down from 3 to 4.
- This is measured during the eval and reported. If it is worse, the context caps come down first.

## Left to the builder

- Exact wording of system prompt v4 and its examples. It is judged by the eval, not by review.
- The chip's exact styling, which follows the existing popup tokens.
- How the transcript tail is read (seek and scan backwards, or read the last 2 MB and split lines).

## Not checked yet

- Whether `CLAUDE_CODE_SESSION_ID` reaches the editor process.
