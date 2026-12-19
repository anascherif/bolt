# Manual test, 2026-12-19

Build: debug, `src-tauri/target/debug/prompt-enhancer.exe`.

## Checked during development

| Check | Result |
|---|---|
| App starts with a tray icon and no window, 42 MB working set | pass |
| `config.toml` created with defaults in `%APPDATA%\prompt-enhancer` | pass |
| Groq key imported from `GROQ_API_KEY` into Credential Manager (`groq.prompt-enhancer`) | pass |
| Ctrl+Shift+Space registered and fires; capture, Groq call and questions popup run end to end | pass |
| Questions view sends `{question_id, question, text}` with `null` for skipped answers | pass (mock harness) |
| Result view: notes by kind, flagged change marked, editable text, footer with backend, model and quota | pass (mock harness) |

## Found

- Pressing the hotkey when the focus is not in a text box (for example a web page) selected and sent the whole page. Fixed: the app now asks Windows UI Automation what has focus, and anything that is not a confirmed text box gets a "Send this text?" step with a preview. UI Automation reported a Chrome page as not editable (checked live).

## Still to run by hand (plan Task 12, step 3)

1. Claude Desktop: bakery prompt, answer 1 question, skip the rest, Keep; clipboard unchanged afterwards.
2. claude.ai in Chrome: code-fix prompt gives no questions; Discard leaves the box unchanged.
3. Hotkey pressed twice quickly: one popup, one request.
4. Image on the clipboard survives an enhancement plus Keep.
5. Target tab closed before Keep: popup says the text is on the clipboard.
6. Invalid Groq key: result still arrives, footer says `opencode` (OpenCode free limit was reached on 2026-12-19, so this may show an error instead).
7. `chrome.exe` in `disabled_apps`, restart: hotkey does nothing in Chrome.
8. Arabic or French accented text survives Keep where the enhancer did not touch it.
9. claude.ai and Claude Desktop message boxes: the hotkey goes straight to the result, with no "Send this text?" step. If the step appears there, UI Automation does not report that box as editable.
10. Hotkey on a web page with no text box focused: "Send this text?" appears; Cancel sends nothing.
