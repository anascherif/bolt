# Bolt

A small Windows tray app. Type a prompt anywhere (Claude Desktop, claude.ai in a browser, Claude Code), press a hotkey, and it rewrites the prompt into a clear, structured one. A popup shows what changed and lets you keep or discard the result.

The rewrite adds expert structure but never facts:

- **Bolt may add:** a role, the goal, who decides what you left open, a workflow, a quality bar and what to report when done, sized to the task. A one-line bug fix stays short; "create a website for gardening" gets the full structure.
- **Bolt never adds:** technologies, features, design choices, numbers or audiences you did not mention.

When something is missing, one of three things happens:

- Choices an expert can make (audience, visual direction, technical approach) are handed to the assistant, with "state your assumptions".
- Facts only you know, such as your business's details, are asked in the popup.
- Questions you skip are passed on as "Before you start, ask me about: ...".

Every section Bolt adds is listed in "What changed".

## Conversation context

Mid-conversation, Bolt knows what you are already working on, so it does not ask for the stack again or treat a follow-up as a new task. When context was used, the result shows "Follow-up to: ..." with a Remove button that redoes the rewrite without it.

- **In Claude Code (Ctrl+G),** Bolt reads, on your machine:
  - the conversation's transcript under `~/.claude/projects`: its first lines and its last 2 MB
  - the project folder's manifest files, such as `Cargo.toml` and `package.json`
- **In other apps,** Bolt remembers the prompts you kept in the same window (same app and window title) in `%APPDATA%\bolt\history.jsonl`. It keeps the last 200, with secrets replaced by `[secret removed]`. A gap of more than 45 minutes starts a new conversation. Claude Desktop shows the same title for every chat, so switching chats there within 45 minutes can give the wrong context: use Remove.

What is sent to the backend with your prompt, at most about 4,000 characters, with secrets replaced as for the prompt:

- the conversation's title
- your first prompt and up to three recent ones
- the end of the last reply
- the project's manifest file names and up to 15 library names from each

During a follow-up the popup asks no questions: anything still open goes under "Before you start, ask me about".

## How it works

1. Press `Ctrl+Shift+Space` with the cursor in a text box. If the cursor is not in a text box (for example on a web page), the popup shows what was copied and asks before sending anything. The first press after Chrome or Claude Desktop starts asks too, even in a text box: both are built on Chromium, which only reports the text box after focus has moved once.
2. The app copies the text (your clipboard is restored afterwards), removes secrets such as API keys and passwords, and sends it to a free model.
3. The popup shows either a few questions or the result:
   - "What changed" lists every change. A change whose quote cannot be found in your text is marked "Not in your text". A file path, URL, ticket ID (such as `AUTH-123`), secret or piece of code in backticks that you wrote but the result left out is marked "Left out".
   - The result is editable.
   - Keep (`Ctrl+Enter`) replaces your text. Discard (`Esc`) leaves it as it was, with the cursor at the end. If you switched window or tab in the meantime, Keep puts the result on the clipboard instead of pasting it. After "Send this text?", the result is pasted and also left on the clipboard.

Where the popup appears depends on where you typed. In a chat box (Claude Desktop, claude.ai, any other app) it is a white card attached to the box: above it when there is room, otherwise below, pointing at it, and shorter with its content scrolling when the box leaves little room on either side. When the box cannot be found it opens near the mouse pointer. In Claude Code (Ctrl+G) and for the terminal message it is a dark panel docked along the bottom of the terminal window. It slides in and fades out; with Windows' "Animation effects" turned off it appears and closes without motion. WebView2 reads that setting when Bolt starts, so after changing it, restart Bolt from the tray.

The hotkey does nothing harmful in a terminal (Windows Terminal, cmd, PowerShell and others): it shows a message instead, because the Ctrl+C it would send stops the running program. It cannot recognise the VS Code integrated terminal, so do not press it there.

Backends are tried in this order, moving to the next when one fails or hits its rate limit:

| Backend | Model | Notes |
|---|---|---|
| Groq | `openai/gpt-oss-120b` | About one second per prompt. Free tier: 100 requests a day and about 8,000 tokens a minute, so roughly 2 prompts a minute. |
| OpenRouter | your `:free` models | Optional, off unless you add a key and models. |

OpenCode (`big-pickle`, through the local `opencode` CLI) is still built in but not in the default order: its free gateway refuses free models for custom agents (see [docs/eval-results.md](docs/eval-results.md)), so it fails after up to about 90 s. Add `"opencode"` to `backend_order` to try it again.

Results are cached, so enhancing the same text twice does not spend a request.

## Memory

Measured on 2026-12-19 after 5 minutes idle (release build):

| Part | Private memory | Working set |
|---|---|---|
| `bolt.exe` | 4.7 MB | 38.4 MB |
| WebView2 for the popup (6 processes) | 132.2 MB | 329.4 MB |

The popup's web view is created at start and kept hidden so it opens instantly. Creating it only when the hotkey is pressed would free the WebView2 memory while idle, at the cost of a slower first frame.

## Install

1. Run `Bolt_0.1.0_x64-setup.exe`. It installs to `%LOCALAPPDATA%\Bolt` for your user only.
2. Get a free Groq key at https://console.groq.com/keys.
3. Right-click the tray icon, choose `Set API keys...`, and paste the key. Keys are stored in Windows Credential Manager, never in a file. If `GROQ_API_KEY` is set in your environment, it is imported on first start.
4. Optional: tick `Start with Windows` in the tray menu.

## Claude Code

Ctrl+A does not select the input in a terminal, so Claude Code uses its external editor instead: set `EDITOR` to the enhancer and press Ctrl+G. See [docs/claude-code-setup.md](docs/claude-code-setup.md).

## Configuration

`%APPDATA%\bolt\config.toml`, opened from the tray menu. A config from the earlier name, `%APPDATA%\prompt-enhancer`, is moved there on first start. Restart the app after changing it. Setting `PE_CONFIG_DIR` makes the app use another folder for its config and cache; the tests use this.

| Key | Default | Meaning |
|---|---|---|
| `hotkey` | `"Ctrl+Shift+Space"` | Global shortcut |
| `backend_order` | `["groq", "openrouter"]` | Order in which backends are tried |
| `opencode_models` | `["big-pickle", "deepseek-v4.1-flash-free"]` | OpenCode models, in order, used only if `"opencode"` is in `backend_order` |
| `openrouter_models` | `[]` | Up to 3 models ending in `:free` |
| `output_format` | `"xml"` | `"xml"` or `"markdown"` |
| `ask_questions` | `true` | Ask before rewriting a vague prompt |
| `max_questions` | `4` | 1 to 4 |
| `working_rules` | `true` | Add "ask before assuming, list assumptions, verify" when the result has no workflow or finish line of its own |
| `use_context` | `true` | Send a short digest of the conversation with the prompt (see Conversation context). `false` sends none and records no history |
| `keep_history` | `true` | Record kept prompts in `history.jsonl` for follow-ups in chat apps |
| `disabled_apps` | `[]` | Exe names where the hotkey does nothing, such as `"chrome.exe"` |
| `fallback_editor` | `"notepad.exe"` | Editor used when `--edit` gets a file that is not a Claude Code prompt |

## Privacy

- API keys, tokens, passwords and private keys are replaced with placeholders such as `[[SECRET_1]]` before anything is sent, and put back in the result on your machine.
- Your prompt text is sent to the backend that answers: Groq or OpenRouter (or OpenCode, if you add it), under their own terms. OpenCode says Big Pickle prompts "may be used to improve the model". `deepseek-v4.1-flash-free` on OpenCode is zero-retention.
- OpenCode runs in its own folder under `%APPDATA%\bolt\sandbox`, with every tool turned off. It does not see your files, your OpenCode history or your skills.

## Development

```
cd src-tauri
cargo test --lib            # unit tests
cargo run --bin eval -- --backend groq   # 24-case quality check, uses about 30 Groq requests
cargo tauri build           # installer in target/release/bundle/nsis
```
