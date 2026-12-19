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

Not scored. OpenCode's server answered "Free usage limit reached" for `big-pickle` and "Unexpected server error" for `deepseek-v4.1-flash-free` all day. Re-run when the limit resets.
