# Configuration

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
| `use_context` | `true` | Send a short digest of the conversation with the prompt (see [Conversation context](how-it-works.md#conversation-context)). `false` sends none and records no history |
| `keep_history` | `true` | Record kept prompts in `history.jsonl` for follow-ups in chat apps |
| `disabled_apps` | `[]` | Exe names where the hotkey does nothing, such as `"chrome.exe"` |
| `fallback_editor` | `"notepad.exe"` | Editor used when `--edit` gets a file that is not a Claude Code prompt |
