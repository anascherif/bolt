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
- From the final review, fixed with tests:
  - The hotkey in a terminal sent Ctrl+C to the running program. Terminal windows are now refused before any key is sent.
  - Alt+F4 on the popup destroyed it, and the hotkey stopped working until restart. Checked live by `cargo test --test popup_close -- --ignored`: the popup is now hidden instead.
  - Keep pasted into whatever tab was active if you had switched tabs. Keep now checks the window title and that the window really came to the front; otherwise the text goes on the clipboard.
  - A request still running after Esc could show its result in the next popup. Each popup now has its own id.
  - Files, rich text and HTML on the clipboard were lost. Every memory-backed format is now saved and put back (text and HTML checked live).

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
11. Hotkey in Windows Terminal with Claude Code running: the popup says to use Ctrl+G, and the typed input is untouched.
12. Esc while "loading", then the hotkey in another window: the second popup shows only its own result.
13. Switch to another Chrome tab before Keep: the popup says the tab changed and the text is on the clipboard; the other tab is untouched.
14. Files copied in Explorer, then an enhancement plus Keep: the files can still be pasted.
15. Ctrl+G in Claude Code with `EDITOR` set: result popup, Keep, the prompt in Claude Code is the result.
16. Keep after "Send this text?": the result is left on the clipboard.
