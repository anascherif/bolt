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
| 1 | Claude Desktop: bakery prompt, questions, Keep | pass (2026-12-20, in a new chat; the draft conversation was not opened). First press after launch asked "Send this text?" (the Chromium limit below); Cancel, second press: 4 questions. One answered, the result used it and listed the other three under ask_first, with no invented design. Keep pasted with line breaks; nothing was sent, and the box was emptied afterwards |
| 2 | claude.ai: code-fix prompt gives no questions; Discard leaves the box unchanged | pass (the text is left selected) |
| 3 | Hotkey twice quickly: one popup, one request | pass (request counter went down by one) |
| 4 | Image on the clipboard survives an enhancement plus Keep | pass (same size and pixel colour) |
| 5 | Target window closed before Keep: text on the clipboard | pass |
| 6 | Invalid Groq key | pass (2026-12-20): the real key was copied to a backup credential, a fake key loaded into a test instance, and the real key put back within seconds (hash checked, then a live Groq call). The popup shows "Every backend failed. Your text was not changed." with Groq's 401 "Invalid API Key" and only a Close button; the text is unchanged. The earlier no-key variant also passes |
| 7 | App in `disabled_apps`: hotkey does nothing | pass with the test window's exe; no popup, no copy, clipboard unchanged |
| 8 | French accents, guillemets and Arabic survive Keep | pass |
| 9 | claude.ai box goes straight to the result; Keep pastes with line breaks | pass, in claude.ai and in Claude Desktop (see 1) |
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
- After Discard the original text stayed selected, so the next key typed replaced it. Fixed on 2026-12-20: Discard sends Ctrl+End to the same window when the text came from a text box (tests `discard_clears_the_selection_only_after_copying_from_a_text_box`, `end_key_is_sent_like_a_real_keyboard`; checked live in a test window).
- With an invalid key the popup showed Groq's raw JSON error. Fixed on 2026-12-20: a 401 now reads "the saved API key was refused. Open the tray menu, choose Set API keys..., and paste a new key." (tests `refused_key_maps_to_key_rejected`, `key_rejected_says_where_to_replace_the_key`; checked live with the same key swap).
- Discard checked live in Claude Desktop too: text typed after Discard went to the end instead of replacing the prompt.
- Claude Desktop shares the Chromium first-press limit: the first hotkey after it starts asks "Send this text?".

## After a restart (2026-12-20)

- Autostart: pass. Windows started Bolt from the HKCU Run value at 01:06:51, three minutes after logon at 01:03:44. The delay comes from Windows running the machine-wide startup entries first, about 30 s each; Bolt came last in the user list.
- Hotkey and Keep in a test window: pass. The popup opened 410 ms after the hotkey and Keep pasted the result. The clipboard was restored.
- The first request after the restart took more than 5 s. A Keep pressed while the popup is still loading does nothing, so nothing was pasted early.

## Popup redesign (2026-12-20)

Installed build from the `popup-redesign` branch, 1920x1080 at 150%, checked while the PC was idle.

- Text box near the top of a test window: the card opened below the box with its pointer. Near the bottom: above. Pass.
- Claude Desktop, new chat, window maximized: the hotkey opened the card above the box with its pointer. Claude Desktop had been running for a while, so this does not cover the first press after it starts. The card shrank to the room above the box and the prompt scrolled inside it. Discard faded out (still visible 50 ms after Esc, hidden after) and the box was left as it was. Pass.
- claude.ai `/new` in a new Chrome window: the loading card sat small on the box, then grew upward into the questions card. Pass.
- Claude Code, Ctrl+G in a scratch folder: dark panel docked along the bottom of the terminal window, full width. Keep wrote the result back into the input. Pass.
- Windows Terminal, hotkey at a `cmd` prompt: the dark docked message, closed with Esc. Pass.
- Long prompt (25 lines): the card stayed on screen, opened at its first line, and the highlighting stayed aligned after scrolling to the end. Pass.
- Windows "Animation effects" off: no slide or fade, frame by frame, after Bolt was restarted. A running Bolt keeps animating until restarted, because WebView2 reads the setting at start. The setting was restored afterwards.

### Found during this run

- The improved prompt opened scrolled to its end. Fixed: it opens at the first line.
- A tall box on a short screen placed the card partly off screen. Fixed: the card stays on screen.
- A card that fits neither above nor below the box covered it, with no pointer, in Claude Desktop's centred new-chat box. Fixed: the card goes to the side with more room and shrinks to it (tests `card_shrinks_into_the_roomier_side`, `card_shrinks_below_when_below_has_more_room`, `fit_result_is_in_css_pixels`). It covers the box only when neither side has 260 px.
- In a shortened card the questions opened scrolled down, hiding the first question. Fixed: they open at the first question.
- Not fixed, separate bug: a prompt of about 9,000 characters (80 lines) fails on Groq with "max completion tokens reached", because the output limit (1,500 tokens) is too small for inputs near the 12,000-character limit. The error card showed it correctly.

## Review fixes (2026-12-20)

Checked live on the installed build, against a test window of our own (BoltTarget), user idle:

- Long prompts: a 9,078-character prompt of 80 distinct lines failed with "max completion tokens reached before generating a valid document" at the old 1,500-token limit. With the limit scaled to the prompt, the same prompt returns a valid result, and so does an 11,942-character one. Groq does not count the requested limit against the 8,000 tokens-per-minute quota: a request asking for 9,000 output tokens was accepted.
- Clicks near the box: with the card above the box, a click 3 px below the window's clipped edge reaches the target and 3 px above it reaches the popup.
- Dragging: the card dragged by its header stays where it was dropped when it later refits (705 to 423 px tall at 76,0), and the click clip is removed once it is moved.
- Discard after these steps closes the popup and leaves the target text unchanged.

Checked in the preview only: Tab order matches the shown order in all four views and both themes; the editor focus ring is 4.7:1 on the editor and 5.0:1 on the card; error and preview text open at the top; each new state reports its height; a short grant holds across states of one session.

Not checked: two monitors with different scaling (no second monitor), and an implausible box rectangle with the cursor on another monitor.

## Conversation context and prompt v4 (2026-12-21)

Installed build from branch `context-craft`.

- Claude Code, by the user: a new request typed mid-conversation, then Ctrl+G. The popup showed "Follow-up to: ..." with Remove, and the rewrite asked no start-of-task questions such as the stack. Pass.
- Popup preview, light and terminal themes: the chip shows the label, and Remove calls `drop_context` with the session id. Pass.

Not checked:
- Remove in the installed app (preview only).
- A second prompt in a chat app (Claude Desktop, a browser chat), where context comes from Bolt's own history of kept prompts.
- Whether Claude Code passes `CLAUDE_CODE_SESSION_ID` to the editor. Bolt falls back to the newest conversation file of the folder changed in the last 10 minutes, so two conversations open in one folder could pick the wrong one.
- Scripted Ctrl+G could not open Claude Code's editor (sent by SendKeys and by keybd_event, 3 runs), and Node does not start a `.cmd` file as the editor, so this check needs a person.
