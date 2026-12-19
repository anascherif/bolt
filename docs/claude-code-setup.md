# Using the enhancer in Claude Code

Claude Code runs in a terminal, where selecting the whole input with Ctrl+A does not work. Use Claude Code's external editor instead: the enhancer stands in for the editor.

## How Claude Code opens the editor

Read from the installed Claude Code binary on 2026-12-19, not yet watched live:

- Ctrl+G opens the current input in an external editor.
- The editor comes from `$VISUAL` or `$EDITOR`. With neither set, Claude Code says "No editor is configured. Set $EDITOR or $VISUAL."
- The command runs through `cmd.exe`, and Claude Code waits for it to exit before reading the file back.
- The temp file name starts with `claude-prompt-`.
- With "Show last response in external editor" turned on, the file holds Claude's last answer above the line `# %%% Write your reply below this line %%%`. The enhancer only reads and rewrites the text below that line.

## Setup

Set the editor for your user account, in PowerShell:

```powershell
[Environment]::SetEnvironmentVariable('EDITOR', "`"$env:LOCALAPPDATA\Prompt Enhancer\prompt-enhancer.exe`" --edit", 'User')
```

Restart the terminal, start Claude Code, type a prompt and press Ctrl+G. The popup opens. Keep writes the result back into Claude Code's input. Discard leaves it as it was.

## Other programs that use EDITOR

Git uses `EDITOR` when `core.editor` is not set. On this machine `core.editor` was set to `vi` on 2026-12-19 so git keeps the editor it used before. When the enhancer is started for a file whose name does not start with `claude-prompt-`, it opens `fallback_editor` from `config.toml` (Notepad by default) and waits for it. To keep git on an editor of your choice regardless:

```powershell
git config --global core.editor "notepad"
```

Windows 11 Notepad can return at once when it opens the file as a tab in a Notepad window that is already open, and git then sees an empty message. If that happens, set `core.editor` to an editor that waits, such as `code --wait`.
