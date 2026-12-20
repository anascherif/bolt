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

## Run by hand, installed build

Build: release, installed with `Bolt_0.1.0_x64-setup.exe /S`, hotkey Ctrl+Shift+Space. Test windows were a small WinForms text box, new Chrome windows and a new Windows Terminal window, so no existing tab or draft was touched.

| # | Check | Result |
|---|---|---|
| 1 | Claude Desktop: bakery prompt, questions, Keep | not run: the open conversation had an unsent draft, and Keep would have replaced it |
| 2 | claude.ai: code-fix prompt gives no questions; Discard leaves the box unchanged | pass (the text is left selected) |
| 3 | Hotkey twice quickly: one popup, one request | pass (request counter went down by one) |
| 4 | Image on the clipboard survives an enhancement plus Keep | pass (same size and pixel colour) |
| 5 | Target window closed before Keep: text on the clipboard | pass |
| 6 | Invalid Groq key | not run: it needs the real key in Credential Manager replaced. Ran instead: only OpenRouter in `backend_order` with no OpenRouter key; the popup explains the missing key and the text is unchanged |
| 7 | App in `disabled_apps`: hotkey does nothing | pass with the test window's exe; no popup, no copy, clipboard unchanged |
| 8 | French accents, guillemets and Arabic survive Keep | pass |
| 9 | claude.ai box goes straight to the result; Keep pastes with line breaks | pass. Claude Desktop not run (see 1) |
| 10 | Page with no text box: "Send this text?"; Cancel sends nothing | pass (request counter unchanged) |
| 11 | Windows Terminal: popup says Ctrl+G, typed input untouched | pass |
| 12 | Esc while loading, hotkey in another window: only its own result | pass |
| 13 | Chrome tab switched before Keep: "tab changed", text on the clipboard | pass |
| 14 | Files copied in Explorer survive | pass (both files still on the clipboard) |
| 15 | Ctrl+G in Claude Code with `EDITOR` set, Keep | pass: Claude Code shows "ctrl+g to edit in Bolt.exe" and the input became the result; nothing was sent |
| 16 | Keep after "Send this text?" leaves the result on the clipboard | pass |

### Found during this run

- A ticket ID such as `AUTH-12345` was dropped by the model and not flagged. Fixed: ticket IDs now count as text that must survive (test `dropped_ticket_id_is_missing`).
- With no usable backend the popup only said "Every backend failed". Fixed: it now says no backend is ready and where to add a key (test `empty_chain_says_which_step_is_missing`, checked live).
- Not fixed, known limit: the first hotkey after Chrome starts asks "Send this text?" even in a text box. Chrome turns its accessibility on at the first UI Automation query but reports the window, not the text box, until focus moves. Reproduced with a throwaway Chrome profile; waiting or searching the tree did not help. The extra step is the safe direction.
- Not fixed, minor: after Discard the original text stays selected, so the next key typed replaces it (Ctrl+Z brings it back).

## After a restart (2026-12-20)

- Autostart: pass. Windows started Bolt from the HKCU Run value at 01:06:51, three minutes after logon at 01:03:44. The delay comes from Windows running the machine-wide startup entries first, about 30 s each; Bolt came last in the user list.
- Hotkey and Keep in a test window: pass. The popup opened 410 ms after the hotkey and Keep pasted the result. The clipboard was restored.
- The first request after the restart took more than 5 s. A Keep pressed while the popup is still loading does nothing, so nothing was pasted early.
