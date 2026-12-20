# Popup Redesign Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Make the Bolt popup a white card attached to the prompt box in GUI apps, and a dark docked panel in Claude Code and terminals, with motion, a fitted size and the "bolt" wordmark.

**Architecture:** A new pure Rust module decides the theme and the window rectangle from an anchor (the text box, a terminal window or the cursor). `app.rs` stores that anchor per session, sends the theme with every state, and exposes `fit_popup` so the page can report its height. The page draws everything (rounded card, shadow, pointer) inside a transparent window, with two themes in one stylesheet.

**Tech Stack:** Rust (Tauri 2.13.1, windows 0.101 UI Automation), plain HTML/CSS/JS, Node 22 for the JS helper tests, Playwright for screenshot checks.

**Spec:** `docs/specs/2026-12-20-popup-redesign-design.md`

## Global Constraints

- Plain HTML, CSS and JS, no framework, no external fonts, works offline.
- Same views, ids, commands and keyboard behaviour as today; existing Rust tests keep passing.
- Visible keyboard focus in both themes; text contrast at least 4.5:1 against its own background.
- All placement maths in physical pixels, the scale factor applied once.
- Light colours: sheet `#ffffff`, ink `#17181c`, muted `#6b6f7b`, line `#e7e8ec`, soft `#f6f7f9`, amber `#e8b931`, answer `#1f8a5b`, flag `#b26b00`, app grey `#8a8f9c`.
- Terminal colours: background `#121417`, inset `#0e1013`, line `#2a2e35`, text `#c9cdd3`, dim `#6b7280`, tags `#5c6370`, sage `#a3be8c`, amber `#d8b56c`, answer blue `#8fa9c4`, removed `#c27c7c`, key chip `#1d2026`.
- Amber appears only in the wordmark cursor and the progress motion.
- Keep hides the window at once. Discard, Cancel and Close fade out over 120 ms first.
- Comments only for the why. No emojis in docs. No AI attribution in commits.

## Review Focus

- A text box on a secondary monitor left of the primary (negative x) at 150% scaling: the card must land on that monitor at the right size. Pinned by `place_on_left_monitor_at_150_percent` (Task 1).
- Very long results: the window stops at 70% of the work area and the prompt scrolls inside. Pinned by `tall_content_is_capped` (Task 1), and by the long-prompt live check (Task 7).
- Very narrow or very wide boxes (a search field, a full-width editor): the width clamps to 440-720 logical px. Pinned by `narrow_and_wide_boxes_clamp_width` (Task 1).
- Pressing the hotkey again during the 120 ms close fade: the new session must open, not be hidden by the old timer. Pinned by the reopen step in the Task 5 preview check and in Task 7.
- Editing the result: the highlighted copy must stay aligned while typing and scrolling. Pinned by `tag_ranges_follow_edits` (Task 4) and the scroll check in Task 7.

---

### Task 1: Pure layout module

**Files:**
- Create: `src-tauri/src/popup_layout.rs`
- Modify: `src-tauri/src/lib.rs` (add `pub mod popup_layout;`)

**Interfaces:**
- Produces:
  - `#[derive(Debug, Clone, Copy, PartialEq, Eq)] pub struct Rect { pub x: i32, pub y: i32, pub w: i32, pub h: i32 }` with `right()`, `bottom()` and `center_x()`.
  - `pub struct Point { pub x: i32, pub y: i32 }`.
  - `#[derive(Serialize)] #[serde(rename_all = "lowercase")] pub enum Theme { Light, Terminal }`.
  - `#[derive(Serialize)] #[serde(rename_all = "lowercase")] pub enum Side { Above, Below, Free, Docked }`.
  - `pub enum Anchor { TextBox { rect: Rect, cursor: Point, monitor: Rect }, Dock { window: Option<Rect>, monitor: Rect }, Cursor { point: Point, monitor: Rect } }`, where `monitor` is the work area.
  - `#[derive(Serialize)] pub struct Placement { pub x: i32, pub y: i32, pub w: i32, pub h: i32, pub side: Side, pub pointer_x: Option<i32> }`. `pointer_x` is in physical px from the window's left edge.
  - `pub fn theme_for(target: &Target) -> Theme`.
  - `pub fn layout(anchor: &Anchor, window_h: i32, scale: f64) -> Placement`. `window_h` is the full window height the page asks for, in physical px.
  - Constants, in logical px: `MARGIN = 24` (transparent margin on each side of the light card), `GAP = 10`, `MIN_W = 440`, `MAX_W = 720`, `FREE_W = 560`, `DOCK_MIN_W = 520`, `EDGE = 8`, `POINTER_INSET = 24`.
- Consumes: `capture::Target` and `capture::is_terminal_host`.

**Rules (from the spec):**
- An anchor is plausible only if `w > 0`, `h > 0`, it lies inside the monitor, and it is smaller than 90% of the monitor in both directions. An implausible text box falls back to the `Cursor` rules.
- TextBox:
  - Card width: anchor width clamped to `[MIN_W, MAX_W]*scale`, centred on `anchor.center_x()`, then kept `EDGE` inside the monitor. Window width is the card width plus `2*MARGIN`.
  - Height: `window_h` capped at 70% of the monitor height.
  - Side: `Above` when `anchor.y - GAP - card_h >= monitor.y + EDGE`, else `Below`. Above, the card's bottom is at `anchor.y - GAP`. Below, the card's top is at `anchor.bottom() + GAP`.
  - `pointer_x`: anchor centre minus window x, clamped so it stays `POINTER_INSET + MARGIN` inside both window edges.
- Cursor: width `FREE_W*scale + 2*MARGIN`, the window top-left at the cursor plus 12 px, kept inside the monitor. `side: Free`, `pointer_x: None`.
- Dock: no margins.
  - With a window: x is the window's x, width is the larger of the window width and `DOCK_MIN_W*scale`, and the bottom is the window's bottom.
  - With no window: width `MAX_W*scale`, centred on the monitor, vertically centred on two thirds of the monitor height.
  - Both are kept inside the monitor. `side: Docked`, height capped at 70%.
- `theme_for`: `Target::File` gives Terminal, a `Target::Window` whose exe is a terminal host gives Terminal, and everything else gives Light.

- [ ] **Step 1: Write the failing tests** in `popup_layout.rs` `mod tests`. Use the monitor `Rect{x:0,y:0,w:1920,h:1040}` and scale 1.0 unless stated.
  - `box_at_bottom_opens_above`: the anchor `{x:400,y:900,w:800,h:90}` with `window_h=300` gives `side == Above`, `w == 720+48`, and `y + h - 24 == 900 - 10`.
  - `box_near_top_opens_below`: the anchor `{x:400,y:40,w:600,h:60}` with `window_h=300` gives `side == Below`, `y + 24 == 110`.
  - `card_stays_inside_monitor`: the anchor `{x:1800,y:900,w:100,h:40}` gives `x + w - 24 <= 1920 - 8` and `pointer_x` within `[48, w-48]`.
  - `whole_window_anchor_falls_back_to_cursor`: the anchor `{x:0,y:0,w:1900,h:1000}` with cursor `{x:500,y:500}` gives `side == Free`, `pointer_x == None`, `x == 512`.
  - `zero_anchor_falls_back_to_cursor`: the anchor `{x:0,y:0,w:0,h:0}` gives `side == Free`.
  - `narrow_and_wide_boxes_clamp_width`: an anchor width of 200 gives `w == 440+48`, and 1600 gives `w == 720+48`.
  - `tall_content_is_capped`: `window_h=2000` gives `h == 728`, which is 70% of 1040.
  - `place_on_left_monitor_at_150_percent`: the monitor `{x:-2560,y:0,w:2560,h:1400}`, scale 1.5, the anchor `{x:-2000,y:1200,w:1000,h:120}` give `w == 1000+72`, with `x >= -2560` and `x + w <= 0`.
  - `dock_fills_terminal_bottom`: Dock with window `{x:100,y:100,w:1200,h:700}` and `window_h=260` gives `x == 100`, `w == 1200`, `y + h == 800`, `side == Docked`.
  - `dock_without_window_centres_lower_third`: gives `w == 720` and `x == (1920-720)/2`.
  - `theme_for_targets`: a File target gives Terminal, a `Window{exe:"WindowsTerminal.exe"}` gives Terminal, and `Window{exe:"Claude.exe"}` and `Window{exe:"chrome.exe"}` give Light.

- [ ] **Step 2: Run** `cargo test --lib popup_layout` in `src-tauri`. Expected: FAIL (module items not defined).

- [ ] **Step 3: Implement the module** to the rules above. Write the clamping as named helpers (`keep_inside`, `plausible`), not as inline arithmetic.

- [ ] **Step 4: Run** `cargo test --lib popup_layout`. Expected: all 11 pass. Then run `cargo test` to check that the full suite passes.

- [ ] **Step 5: Commit** `feat: pure layout rules for the anchored popup`.

### Task 2: Read the anchor from Windows

**Files:**
- Modify: `src-tauri/src/capture.rs` (`focused_element`, plus a new helper)

**Interfaces:**
- Produces:
  - `pub fn focused_element() -> (Focus, Option<Rect>)`. The rect comes from `CurrentBoundingRectangle()`, converted to `Rect`.
  - `pub fn client_rect(hwnd: isize) -> Option<Rect>`: the client area in screen coordinates, via `GetClientRect` and `ClientToScreen`. Returns `None` if the window is gone.
  - `pub fn foreground_hwnd() -> Option<isize>`.
- Consumes: `popup_layout::Rect`.

- [ ] **Step 1: Write the failing tests:**
  - `bogus_handle_has_no_client_rect`: `client_rect(0x7fff_fff0)` gives `None`.
  - `uia_rect_converts`: `rect_from_uia(RECT{left:10,top:20,right:110,bottom:70})` gives `Rect{x:10,y:20,w:100,h:50}`.
  - `inverted_uia_rect_is_none`: `rect_from_uia` with `right < left` gives `None`.
- [ ] **Step 2: Run** `cargo test --lib capture::`. Expected: FAIL (functions not defined).
- [ ] **Step 3: Implement** `rect_from_uia(r: RECT) -> Option<Rect>` (a private helper), the new `focused_element` return value, `client_rect` and `foreground_hwnd`. Update the one caller in `app.rs::start_session` to take `.0` for the focus until Task 3 uses the rect. Add the `Win32_Graphics_Gdi` feature only if `ClientToScreen` needs it.
- [ ] **Step 4: Run** `cargo test`. Expected: all pass.
- [ ] **Step 5: Commit** `feat: read the focused text box and terminal rectangles`.

### Task 3: Wire layout and theme into the app

**Files:**
- Modify: `src-tauri/src/app.rs` (AppState, start_session, show/hide, emit, a new command, run_edit), `src-tauri/tauri.conf.json`

**Interfaces:**
- Consumes: everything Task 1 produces; `focused_element`, `client_rect` and `foreground_hwnd` from Task 2.
- Produces:
  - `AppState.layout: Mutex<LayoutState>`, where `pub struct LayoutState { pub theme: Theme, pub anchor: Option<Anchor>, pub scale: f64 }`.
  - Every payload emitted through `emit_state` gains `"theme": "light"|"terminal"` and `"session": <u64 or null>`.
  - A new command: `#[tauri::command] fn fit_popup(app, state, height: f64) -> Result<FitResult, String>`, where `#[derive(Serialize)] pub struct FitResult { pub side: Side, pub pointer_x: Option<f64> }`. `height` is in CSS px. `pointer_x` is converted back to CSS px from the window's left edge.
  - `pub fn decorate(payload: Value, theme: Theme, session: Option<u64>) -> Value` (pure, tested).

- [ ] **Step 1: Write the failing tests** in `app.rs` `mod tests`:
  - `decorate_adds_theme_and_session`: `decorate(json!({"kind":"loading"}), Theme::Terminal, Some(7))` gives `{"kind":"loading","theme":"terminal","session":7}`.
  - `decorate_keeps_other_fields`: an error payload keeps `message`.
- [ ] **Step 2: Run** `cargo test --lib app::`. Expected: FAIL.
- [ ] **Step 3: Implement:**
  - `start_session`:
    - Build the anchor after capture. A window target with a plausible rect gives `TextBox`. A terminal-host capture error gives `Dock{window: client_rect(hwnd)}`. A file target gives `Dock{window: foreground terminal client rect}`. Anything else gives `Cursor`.
    - The monitor is `monitor_from_point(...).work_area()`, and the scale comes from that monitor.
    - Store `LayoutState`, then position with `layout(anchor, LOADING_H*scale, scale)` (`LOADING_H = 150` CSS px including margins) before `show()`.
  - `run_edit`: record `foreground_hwnd()` at start, before any window of ours exists, and use it for the Dock anchor.
  - `emit_state`: apply `decorate` with the current theme and session id.
  - `fit_popup`:
    - Run `layout` with the stored anchor and `height*scale`, then set position and size in one call each, through `PhysicalPosition` and `PhysicalSize`.
    - With no anchor stored (the keys window or a stale call), return Err.
  - Replace `show_popup_near_cursor` with `show_popup(app)`, which uses the stored anchor. `show_error` with no session uses `Cursor`, with the theme already stored.
  - Register `fit_popup` in `invoke_handler`.
  - In `tauri.conf.json`, the popup gets `"transparent": true`, `"shadow": false` and `"resizable": false`.
- [ ] **Step 4: Run** `cargo test` and `cargo clippy --all-targets`. Expected: all tests pass, and no new clippy warnings beyond the 5 known ones.
- [ ] **Step 5: Commit** `feat: anchor the popup and send its theme`.

### Task 4: JS helpers with Node tests

**Files:**
- Create: `ui/format.js`, `tests/ui/format.test.cjs`

**Interfaces:**
- Produces, as globals in the browser and via `module.exports` in Node:
  - `tagRanges(text) -> Array<{start, end, kind: "tag"|"heading"}>`. A tag is `<` followed by an optional `/`, a name of `[A-Za-z_][\w-]*` and `>`. A heading is a line starting with `#`. Ranges are sorted and do not overlap.
  - `diffSymbol(kind, flagged) -> {sym, tone}`:
    - flagged gives `{sym:"!", tone:"flag"}`;
    - `from_answer` gives `">", "answer"`;
    - `scaffolding` and `other` give `"+", "add"`;
    - `removed` and `dropped` give `"-", "removed"`;
    - `structure`, `clarified` and `typo` give `"~", "dim"`.
  - `pillTone(kind) -> "ink"|"answer"|"app"|"muted"`:
    - `structure` and `clarified` give ink;
    - `from_answer` gives answer;
    - `scaffolding` and `other` give app;
    - `typo`, `removed` and `dropped` give muted.

- [ ] **Step 1: Write the failing tests** (Node `assert`, run with `node tests/ui/format.test.cjs`):
  - `tag ranges cover open and close tags`: `"<task>\nX\n</task>"` gives two tag ranges, `[0,6]` and `[9,16]`.
  - `text that only looks like a tag is not a tag`: `"a < b > c"` gives `[]`.
  - `heading lines are ranges`: `"# Goal\ntext"` gives `[{start:0,end:6,kind:"heading"}]`.
  - `tag_ranges_follow_edits`: inserting `"new "` at index 6 of `"<task>Rename</task>"` moves the second range by 4.
  - `diff symbols per kind`: covers every kind in `KIND_LABEL` in `popup.js`, flagged and not.
- [ ] **Step 2: Run** `node tests/ui/format.test.cjs`. Expected: FAIL (cannot find module).
- [ ] **Step 3: Implement** `ui/format.js`. End it with `if (typeof module !== "undefined") module.exports = { tagRanges, diffSymbol, pillTone };`.
- [ ] **Step 4: Run** the tests. Expected: all pass, exit code 0.
- [ ] **Step 5: Commit** `feat: prompt highlighting and change symbols`.

### Task 5: Popup markup, styles and behaviour

**Files:**
- Modify: `ui/index.html`, `ui/popup.css` (rewrite), `ui/popup.js`
- Create: `tools/preview/preview.html` (dev only, outside the shipped `ui` folder; stubs `window.__TAURI__` and renders each state in both themes)

**Interfaces:**
- Consumes: `format.js` (Task 4); the `fit_popup` command and the `theme` and `session` fields (Task 3).
- Produces:
  - DOM:
    - `body.popup` carries `theme-light` or `theme-terminal` and `side-above`, `side-below`, `side-free` or `side-docked`.
    - `.card` wraps the header and `main`.
    - The header holds `.wordmark` ("bolt" plus `.cursor`), `#title` and `#count`.
    - The result view holds `#flags` (amber rows), `#changes` (pills in light, diff lines in terminal), `#output` (the textarea) over `#output-hl` (a `pre`, `aria-hidden`), and `.actions`.
  - CSS variable `--pointer-x`, set from the `fit_popup` result.

- [ ] **Step 1: Build the preview harness first.**
  - `tools/preview/preview.html` loads `../../ui/popup.css`, `../../ui/format.js` and `../../ui/popup.js`, with a stub where `invoke("fit_popup")` returns a fixed placement and the other commands log to the console.
  - Buttons render: loading, questions, result (with one flagged change), confirm and error, each in both themes.
- [ ] **Step 2: Implement the markup and CSS** to the spec's Light card, Terminal panel and Motion sections:
  - Light: 14 px radius, the three-layer shadow, the 14 px pointer placed by `--pointer-x` on the anchor side, the top-edge sweep while loading, and pills.
  - Terminal: full-bleed with no margins, a header row with a blinking cursor, a braille spinner, diff lines, a key row, and `?` questions.
  - View changes: `.card` animates its height over 160 ms, and the new view fades in.
  - Questions, confirm and error views use both themes, as the spec describes. The error message sits in the inset.
  - The light footer reads "Groq, 80 of 100 left today" (or "From cache"). The terminal header shows `79/100` on the right.
  - `@media (prefers-reduced-motion: reduce)` removes transforms and sweeps and shows "Working...".
  - The highlighted copy behind the textarea uses identical font, padding, line-height and wrapping. Scroll is synced on `scroll` and `input`.
- [ ] **Step 3: Implement the behaviour in `popup.js`:**
  - Apply the theme from each payload.
  - Play the open animation when `payload.session` differs from the last one seen, cancelling any pending close timer.
  - A ResizeObserver on `.card` calls `fit_popup` with the `body` height, then applies `side` and `pointer_x`.
  - Discard, Cancel, Close and Esc run the 120 ms close, then `invoke`.
  - Keep invokes at once.
  - Changes render as pills or diff lines through `pillTone` and `diffSymbol`. Flags stay first, with the existing reason texts.
- [ ] **Step 4: Check with Playwright.**
  - Open `tools/preview/preview.html` with `file://`, take a screenshot of every state in both themes, and compare them with the approved mockups (`.superpowers/brainstorm/1536-1797771280/content/look.html` and `mark-and-palette-v2.html`).
  - Also screenshot with reduced motion emulated.
  - Reopen check: trigger a close, then a new session within 60 ms. Expected: the card stays visible.
- [ ] **Step 5: Commit** `feat: light card and terminal panel for the popup`.

### Task 6: Keys window in the light style

**Files:**
- Modify: `ui/keys.html`

- [ ] **Step 1: Restyle.**
  - Add `class="theme-light"` to its body; it shares `popup.css` but not the transparent background.
  - Put the wordmark in its header, and use the light inputs and buttons.
  - Keep the ids and behaviour.
- [ ] **Step 2: Check.** Load it in the preview harness with a stub, take a screenshot, and check the contrast and focus rings.
- [ ] **Step 3: Commit** `style: keys window matches the light card`.

### Task 7: Build, install and check live

**Files:**
- Modify: `README.md` (one paragraph on where the popup appears and the two themes), `docs/manual-test-2026-12-19.md` (a new section for the redesign checks)

- [ ] **Step 1: Run** `cargo test`, `node tests/ui/format.test.cjs` and `cargo clippy --all-targets`. Expected: all green, with no new clippy warnings.
- [ ] **Step 2: Build and install.** In `src-tauri`, run `cargo tauri build --bundles nsis`. Stop the running Bolt by its pid, install with `/S`, and start it.
- [ ] **Step 3: Check live.**
  - Before each GUI step, check the idle time and the foreground window, and screenshot every popup.
  - Claude Desktop, new chat:
    - First press: the cursor fallback.
    - Second press: the card above the box with its pointer, and the size change from loading to questions to result.
    - Discard fades out.
  - Chrome, new window, claude.ai `/new`: same.
  - A test window near the top of the screen: the card opens below.
  - A long prompt of about 80 lines: the height is capped and the highlight stays aligned while scrolling.
  - Reopen during the close fade: the new popup stays.
  - Claude Code, Ctrl+G in a scratch folder: the docked dark panel; Keep writes back.
  - Windows Terminal hotkey: the dark docked message.
  - Windows "Animation effects" off: no motion.
- [ ] **Step 4: Document and commit** `docs: record the popup redesign checks`, then push to `origin main`.
