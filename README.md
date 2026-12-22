<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="docs/assets/logo-dark.svg">
    <img src="docs/assets/logo-light.svg" alt="bolt" width="260">
  </picture>
</p>

<h3 align="center">Turn a rough prompt into the one a senior prompt engineer would write.<br>One hotkey, in any app.</h3>

<p align="center">
  <img src="https://img.shields.io/badge/platform-Windows%2010%20%7C%2011-17181c" alt="Windows 10 and 11">
  <img src="https://img.shields.io/badge/built%20with-Rust%20%2B%20Tauri%202-17181c" alt="Built with Rust and Tauri 2">
  <img src="https://img.shields.io/badge/model-free%20tier-e8b931" alt="Runs on a free model tier">
  <img src="https://img.shields.io/badge/secrets-never%20sent-e8b931" alt="Secrets are never sent">
  <a href="LICENSE"><img src="https://img.shields.io/badge/license-MIT-17181c" alt="MIT license"></a>
</p>

<p align="center">
  <a href="#install">Install</a> ·
  <a href="#what-it-does">What it does</a> ·
  <a href="docs/how-it-works.md">How it works</a> ·
  <a href="#privacy">Privacy</a> ·
  <a href="#contributing">Contributing</a>
</p>

<p align="center">
  <img src="docs/assets/popup-light.png" alt="Bolt's popup in a chat app: the improved prompt, what changed, Keep and Discard" width="49%">
  <img src="docs/assets/popup-terminal.png" alt="Bolt's dark panel in Claude Code: a follow-up that already knows the project's stack" width="49%">
</p>

You type `create a website about gardening` into Claude, ChatGPT or Claude Code. You press `Ctrl+Shift+Space`. A couple of seconds later the box holds a prompt with a role, a goal, a work plan, a quality bar and a finish line, and the assistant knows which decisions are its own. You press `Ctrl+Enter` and send it.

<details>
<summary><b>See the full rewrite of "create a website about gardening"</b></summary>

```xml
<role>
Act as an experienced web designer and developer who builds real products for real people.
</role>

<task>
Build a complete, engaging website about gardening.
</task>

<goal>
Give the site a clear purpose and make it genuinely useful to people interested in gardening.
</goal>

<autonomy>
You decide the audience, the concept, the content, the features, the visual direction and the technical approach. State each assumption in one line before you start, then keep going. Ask me only if a decision cannot reasonably be made from the project and this prompt.
</autonomy>

<workflow>
- Inspect any existing assets or guidelines before starting.
- Define a focused concept and the main needs of the garden-enthusiast audience.
- Design and build the site, following best practices and the chosen technical stack.
- Review the result for content completeness, navigation clarity, responsiveness and accessibility, and fix any issues.
</workflow>

<quality_bar>
- A distinctive visual identity that fits gardening, not a generic template.
- All pages contain real, relevant content; no placeholder text.
- Clear navigation and easy completion of key tasks.
- Accessible from the start: readable text, keyboard operability, meaningful labels, sufficient contrast.
- Works well on both small and large screens.
- Maintainable code that follows common conventions and does not add unnecessary complexity.
</quality_bar>

<completion>
When finished, list the files you created or modified, explain how to run or view the site, and briefly summarise the concept, major features, and any remaining open items.
</completion>
```

This is unedited output from Bolt's quality test suite.
</details>

## What it does

**Works where you already type.** Claude Desktop, claude.ai or any chat in the browser, any text box on Windows. In Claude Code, set Bolt as the editor and press `Ctrl+G`.

**Adds expertise, never your decisions.** Bolt adds what a senior prompt engineer would: a role, the goal, a workflow, a quality bar, a finish line and the engineering safeguards an expert insists on. It never picks your stack, your features or your design. For anything people look at, the assistant gets full creative freedom and is asked for something distinctive, not a template.

**Sized to the task.** A one-line bug fix stays one line plus a finish line. A vague idea gets the full structure.

**Knows your conversation.** Mid-conversation, Bolt reads what you are already building (the Claude Code transcript and your project's `package.json` or `Cargo.toml`), so a follow-up never asks for the stack again. The popup shows "Follow-up to: ..." with a one-click Remove.

**Checks its own work.** Every change is listed. A change that claims to quote you but does not is flagged. A file path, URL, ticket ID or piece of code you wrote that went missing is flagged too.

**Asks only what only you know.** "A website for my bakery" gets up to four short questions about your bakery. Skip them and the assistant is told to ask you before it starts.

**Free and light.** Runs on Groq's free tier. The app itself is a few MB of native Rust; the popup is preloaded so it opens instantly.

## How it works

![How Bolt rewrites a prompt: capture, remove secrets, add context, cache, free model, check every change, popup](docs/assets/architecture.svg)

Everything except the model call happens on your PC. Secrets are replaced with placeholders before the request and put back after it. The model must answer in a fixed JSON contract, which Bolt verifies before showing you anything. The full details are in [docs/how-it-works.md](docs/how-it-works.md).

## Install

1. Download `Bolt_0.1.0_x64-setup.exe` from [Releases](https://github.com/anascherif/bolt/releases) and run it. It installs for your user only, no admin rights needed.
2. Get a free Groq API key at [console.groq.com/keys](https://console.groq.com/keys).
3. Right-click the tray icon, choose **Set API keys...**, and paste it. Keys go to Windows Credential Manager, never to a file.
4. Optional: tick **Start with Windows** in the tray menu.

| Where | Shortcut |
|---|---|
| Any app | `Ctrl+Shift+Space` in a text box |
| Claude Code | `Ctrl+G` once Bolt is your editor ([setup](docs/claude-code-setup.md)) |
| In the popup | `Ctrl+Enter` keep, `Esc` discard |

Settings live in `%APPDATA%\bolt\config.toml`: the hotkey, backends, XML or Markdown output, questions on or off, and more. See [docs/configuration.md](docs/configuration.md).

## Privacy

- API keys, tokens, passwords and private keys are replaced with placeholders such as `[[SECRET_1]]` before anything leaves your PC, and restored in the result on your PC.
- Your prompt, and at most about 4,000 characters of conversation context, go to the model provider that answers (Groq, or OpenRouter if you add it) under its own terms. Turn context off with `use_context = false`.
- No account, no telemetry, no server of ours.

## Quality

Bolt ships with a quality test suite of 24 real prompts: vague ideas, precise code fixes, leaked secrets, prompt injections and mid-conversation follow-ups. Each one checks that nothing you wrote is lost, no secret is sent, and no stack or design is invented. Results, including what still fails, are in [docs/eval-results.md](docs/eval-results.md).

## Contributing

Issues and pull requests are welcome. Good places to start:

- macOS and Linux support (the capture and window code is Windows-only today)
- recognising the VS Code integrated terminal
- more backends, including local models
- new test cases in `prompts/eval/cases.json` for prompts Bolt handles badly

```
cd src-tauri
cargo test                               # 196 unit tests
node ../tests/ui/format.test.cjs         # popup tests
cargo run --bin eval -- --backend groq   # quality suite, about 30 Groq requests
cargo tauri build --bundles nsis         # installer in target/release/bundle/nsis
```

The system prompt is [prompts/enhancer.v4.md](prompts/enhancer.v4.md). The diagram and logo are generated by [tools/readme-art](tools/readme-art). The diagram's editable source is [docs/assets/architecture.excalidraw](docs/assets/architecture.excalidraw), and its font is Excalifont (SIL Open Font License).

## License

[MIT](LICENSE)
