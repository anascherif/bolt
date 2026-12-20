# Bolt popup redesign

Date: 2026-12-20. Status: proposed, waiting for approval.

## Why

Today the popup is a fixed 560 x 520 square-cornered window that appears instantly, 12 px from the mouse pointer, in Windows' light or dark colours. It does not look like it belongs to the prompt it is improving: it can open far from the text box, it pops in with no transition, and it looks the same in Claude Desktop as in a terminal.

The user wants two things:

1. Where it appears: attached to the prompt box it is improving.
2. How it appears: a well-designed card that opens smoothly, white for Claude Desktop and AI sites, and a dark terminal-style panel for Claude Code and terminals.

The user asked for something that impresses, not a reskin.

## Goals

- In a GUI app (Claude Desktop, a browser, any non-terminal window), the popup is a white card that opens just above or below the focused text box, as wide as the box, with a small pointer at the box.
- From Claude Code (Ctrl+G, the `--edit` path) and for the "terminal" message, the popup is a dark panel docked along the bottom edge of the terminal window, full width.
- Both open with a short animation and close with a shorter one. While Bolt works, a single signature motion shows progress.
- The window fits its content: small while loading, taller for a result, capped so it never covers the screen.
- The wordmark "bolt" followed by a block cursor replaces the blue bar in the header. The cursor is static in the light card and blinks in the terminal panel.

## Non-goals

- Windows 11 Mica or Acrylic backgrounds (approach 2, declined for now).
- A dark version of the light card. The user asked for white in GUI apps, whatever the Windows theme.
- A new tray icon. It can come later from the same wordmark.
- Changing what the popup shows (questions, changes, result, confirm, error), the keys, or how Keep and Discard behave.

## Anti-goals

- The popup must not cover the text box it was opened from.
- Motion must never delay Keep: Keep hides the window at once, as today.
- No decorative gradients, glass, glow or emoji. The amber accent appears in two places only: the cursor in the wordmark and the progress motion.
- The redesign must not need a network connection or an installed font beyond what Windows 10/11 ships.

## Approaches

1. Restyle the one existing window, add theming and anchoring (chosen). One set of views, two themes chosen per session, the window made transparent so the page draws the rounded card, shadow and pointer.
2. The same with Windows 11 Mica/Acrylic via an extra crate. Declined: an extra dependency, weaker text contrast over busy backgrounds, Windows 10 fallback.
3. Two separate windows, one per theme. Declined: every view twice for little visible gain.

## Decided by the user

- Approach 1.
- Light card for GUI apps, dark terminal panel for Claude Code and terminals.
- Mark B: the word "bolt" followed by a block cursor.
- The calmer terminal palette shown on 2026-12-20 (muted amber, sage, greys), not the brighter first one.
- The result layout from the first mockup: change tags above the prompt in the light card, a diff-style list in the terminal panel.

## Design

### Theme choice (Rust)

- `Target::File` (Claude Code through `--edit`) gives the terminal theme.
- The terminal-host message (hotkey pressed in a terminal) gives the terminal theme.
- Every other window target gives the light theme.

The theme is sent to the page with every state it emits, so a late event can never show the wrong theme.

### Placement (Rust)

At capture time, the UI Automation call that already reads the focused element's control type also reads its `CurrentBoundingRectangle`, in physical pixels.

A pure function decides where the card goes, so it can be unit tested:

```
place(anchor: Option<Rect>, monitor: Rect, cursor: Point, card: Size) -> Placement
Placement { x, y, width, side: Above | Below | Free, pointer_x: Option<i32> }
```

- The anchor is used only if it is plausible: non-zero, inside the monitor, and smaller than 90% of the monitor in both directions. Chromium's first-press answer (the whole window pane) fails this test.
- Width: the anchor width, clamped to 440-720 logical px. The card is centred on the anchor, then kept 8 px inside the monitor.
- Side: above the anchor if the card fits between the anchor's top and the monitor's top, otherwise below. Chat boxes sit at the bottom of the window, so above is the usual case.
- Gap: 10 px between the card and the anchor, with the pointer centred on the anchor's horizontal middle, clamped so it stays 24 px inside the card's corners.
- No plausible anchor: today's behaviour, near the cursor, with no pointer (`side: Free`).

When the content height changes, the window grows or shrinks around the anchored edge. Above the box, the bottom edge stays put; below the box, the top edge stays put. Height is capped at 70% of the monitor height. Beyond that, the prompt area scrolls.

Terminal docking: in `--edit` mode the foreground window at start is the terminal that launched Claude Code. If it is a terminal host, the panel takes the full width of that window's client area (minimum 520 logical px) and sits on its bottom edge. Otherwise the panel is centred on the cursor's monitor, in the lower third.

The docked panel covers Claude Code's input line. That is intended: while Ctrl+G is open, Claude Code waits for the editor, and the panel shows the same text.

### Window (Tauri)

- The popup window becomes transparent, with no system shadow. The page draws the card inside a transparent margin of 16 px on each side (24 px under the card for the shadow and pointer). The margin is part of the window size the page reports.
- The page measures its card with a ResizeObserver and calls a new command, `fit_popup(height_css_px)`. Rust converts with the window's scale factor, applies the placement rule above, and sets the position and size in one step.

### Motion

- Light card opening: 180 ms, opacity 0 to 1, 10 px rise and scale 0.98 to 1. The transform origin is on the side of the pointer.
- Terminal panel opening: 200 ms, slides up from the terminal's bottom edge.
- Closing (Discard, Cancel, Close): 120 ms fade, then the window hides. Keep hides at once, with no animation.
- Progress, light: a 2 px line along the card's top edge, with a short amber segment sweeping across it every 1.1 s.
- Progress, terminal: a braille dot spinner in the header and a blinking block cursor after "rewriting".
- View changes inside the card (loading to questions to result): a 160 ms height transition and a fade of the new content. No movement elsewhere.
- `prefers-reduced-motion`: no transforms or sweeps. Views switch at once, and progress becomes a static "Working..." line.

### Light card

- Colours: sheet `#ffffff`, ink `#17181c`, muted `#6b6f7b`, line `#e7e8ec`, soft `#f6f7f9`, amber `#e8b931` (wordmark cursor and progress only), answer `#1f8a5b`, flag `#b26b00`, app grey `#8a8f9c`.
- Type: Segoe UI Variable Text 13.5/1.5 for text, Segoe UI Variable Display semibold for the wordmark, Cascadia Mono 11.5 for prompt tags.
- Shape: 14 px radius, shadow `0 18px 40px rgba(17,19,26,.16), 0 3px 8px rgba(17,19,26,.08), 0 0 0 1px rgba(17,19,26,.06)`, and a 14 px rotated-square pointer.
- Header: the wordmark, the view title in muted text, and on the right a short count ("4 changes", or "1 to check").
- Result:
  - Unflagged changes are pills: a dot coloured by kind (ink for reorganised and made explicit, green for "from your answer", grey for "added by the app", muted for spelling) and the summary.
  - Flagged changes come first as full-width amber rows, with the existing reason text ("You wrote this, but the result left it out - add it back before keeping").
  - The prompt sits in a soft inset. It stays an editable textarea, with a highlighted copy behind it: XML tags (`<...>`) and Markdown headings are drawn in Cascadia Mono grey, and the content in the normal font colour. The copy is redrawn on every input so edits stay aligned.
- Footer: quota text on the left ("Groq, 80 of 100 left today", or "From cache"), then Discard (outlined) and Keep (ink, white text) with their key hints.
- Questions, confirm and error views use the same card, inset and buttons. The error view shows its message in the inset.

### Terminal panel

- Colours: background `#121417`, inset `#0e1013`, line `#2a2e35`, text `#c9cdd3`, dim `#6b7280`, prompt tags `#5c6370`, sage `#a3be8c`, amber `#d8b56c`, answer blue `#8fa9c4`, removed `#c27c7c`, key chip `#1d2026`.
- Type: Cascadia Mono 13/1.6 everywhere.
- Header row: the wordmark with a blinking amber block, then `──` and the backend and model in dim text, then the quota on the right.
- Changes as diff lines:
  - `~` grey: reorganised, made explicit, spelling.
  - `+` sage: added by the app.
  - `>` blue: from your answer.
  - `-` muted red: removed.
  - `!` amber: flagged, with the reason.
- The prompt sits in the inset as an editable textarea with the same tag highlighting, in the terminal colours.
- Key row: `ctrl+enter keep   esc discard`, with keys drawn as small chips.
- Questions: each question on a dim line starting with `?`, with the answer input underlined in the line colour.

### Keys window

The "Set API keys" window takes the light card's colours, type and buttons, with the wordmark in its header. Its layout stays as it is.

## Constraints

- Plain HTML, CSS and JS, no framework, no external fonts, works offline.
- Same views, ids, commands and keyboard behaviour as today. The existing Rust tests keep passing.
- Visible keyboard focus in both themes. Text contrast is at least 4.5:1 against its own background.
- Per-monitor DPI: all placement maths is done in physical pixels, with the scale factor applied once.

## Left to the builder

- The exact way the highlighted copy is kept aligned with the textarea (shared font metrics, synced scroll).
- Whether the progress sweep uses a pseudo-element or a small inline SVG.
- The wording of view titles, as long as it stays as plain as today's.

## How it will be checked

- Unit tests:
  - `place` for: above, below when there is no room above, clamping at monitor edges, a too-large anchor falling back to the cursor, a zero anchor, and pointer clamping.
  - The theme choice for file targets, terminal hosts and GUI windows.
- Live, on the installed build:
  - Claude Desktop: the card above the box with its pointer, and the size change from loading to result.
  - Chrome on claude.ai: same.
  - First press after Chromium starts: the cursor fallback, with no pointer.
  - My test window near the top of the screen: the card opens below.
  - Claude Code Ctrl+G: the docked dark panel.
  - Windows Terminal hotkey: the dark message.
  - Discard and Keep timing.
  - Reduced motion turned on.
- Screenshots of each, compared with the approved mockups.
