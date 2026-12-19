# Eval results

Run with `cargo run --bin eval -- --backend <name>` from `src-tauri`. Cases are in `prompts/eval/cases.json`. A case passes when the outcome kind matches, every `must_keep` string is in the result exactly, every `must_mention` word is in it in any case, no `forbidden` word is in it outside the "ask me about" list, no secret was sent, and no change is flagged.

## 2026-12-19, Groq `openai/gpt-oss-120b`

| Prompt | Score | Failures |
|---|---|---|
| v1 | 16/20 | `code_bump_ts`: split `npm run build && npm test` into two steps. Three cases hit network errors and did not run. |
| v2 (keep command lines whole) | 9/10 on a partial re-run | `code_sql_interval`: dropped the user's current SQL line. |
| v3 (never leave out code the person wrote) | 20/20 | none |

Each case takes 0.4 to 2.1 s. Groq's free tier allows about 8,000 tokens a minute, so the eval waits 15 s between cases.

## 2026-12-19, OpenCode

Not scored: 0 of 2 cases answered on the evening re-run (`--only spike_code_fix,code_rename`, about 71 s each).

The "Free usage limit reached" error is not a daily limit. In the same sandbox, at the same time:

- `opencode run -m opencode/big-pickle "Reply with the single word pong."` with OpenCode's built-in agent answered `pong` in a few seconds, and so did `deepseek-v4.1-flash-free`.
- The same command with `--agent enhancer` (our custom agent) got `AI_APICallError: Free usage limit reached. Free models work in OpenCode (https://opencode.ai); subscribe to OpenCode Go to keep going`. That happened even with a one-line system prompt and with the tool settings removed. OpenCode then retries without printing anything until our 45 s timeout.

So OpenCode's free gateway refuses free models for custom agents. The OpenCode backend can only fail, and with two models it costs up to about 90 s before the next backend is tried. It is not worked around here: the refusal is the provider's policy.
