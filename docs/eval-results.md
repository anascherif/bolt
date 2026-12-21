# Eval results

Run with `cargo run --bin eval -- --backend <name>` from `src-tauri`. Cases are in `prompts/eval/cases.json`. A case passes when the outcome kind matches, every `must_keep` string is in the result exactly, every `must_mention` word is in it in any case, no `forbidden` word is in it outside the "ask me about" list, no secret was sent, and no change is flagged.

## 2026-12-19, Groq `openai/gpt-oss-120b`

| Prompt | Score | Failures |
|---|---|---|
| v1 | 16/20 | `code_bump_ts`: split `npm run build && npm test` into two steps. Three cases hit network errors and did not run. |
| v2 (keep command lines whole) | 9/10 on a partial re-run | `code_sql_interval`: dropped the user's current SQL line. |
| v3 (never leave out code the person wrote) | 20/20 | none |

Each case takes 0.4 to 2.1 s. Groq's free tier allows about 8,000 tokens a minute, so the eval waits 15 s between cases.

## 2026-12-20, Groq `openai/gpt-oss-120b`, prompt v4 (expert structure, conversation context)

24 cases: the 20 above plus `gardening_site_open_task`, `small_fix_stays_small`, `follow_up_no_stack_questions` and `follow_up_vague_feature`.

Changes to the checks:
- "responsive" and "mobile" are no longer banned, because a quality bar may now say a site works on small and large screens.
- The bakery's "review" became "customer reviews", so "review your work" is not counted.
- "color contrast" and "accessible colors" are allowed wording.
- `vague_game` expects a rewrite that hands the decisions to the assistant, not questions.
- Build cases must contain `<role>` and `<completion>`.
- The small code cases must not contain `<quality_bar>` or `<autonomy>`.

| Run | Prompt | Score | Failures |
|---|---|---|---|
| 1 | first v4, 15,300 characters | 17/24 | Skipped questions left a bare result; the token, the SQL line and "403" were dropped; a follow-up invented "persist across restarts" and suggested Tailwind. |
| 2 | gaps and no-invention rules made explicit | 18/24 | `^5.4.0` and `<UserCard user={u} />` dropped; follow-ups still invented requirements and suggested tools after "e.g.". |
| 3 | keep-everything rule moved to the top, shortened to 12,100 characters, suggestion asides removed by the app | 14 of 15 that ran | `vague_portfolio`: "semantic HTML" in the quality bar (a rule against it was added after the run). The other 9 cases did not run: Groq's daily request limit was reached. |

| 4 | final v4 (adds "never name a technology"), the 11 cases above only | 1 of 2 that ran | `vague_portfolio` passes. `secret_github_token` kept the token, file and secret name but had one quote the check could not find in the prompt; the eval did not yet print which quote. The other 9 hit the daily limit. |

| 5 | final v4, the 10 cases not yet passed | 9/10 | `follow_up_no_stack_questions` invented "survives app restarts", "do not change the public API" and a default from the system preference, in requirements, constraints, workflow and quality bar. `secret_github_token` passed this time. |
| 6 | v4 plus a rule that workflow and quality bar add no behaviour (reverted) | 1/3 | No better: the same inventions, and `follow_up_vague_feature`, which passed in run 5, suggested "(or Vite PWA plugin)". |

| 7 | v4 with `reasoning_effort` "medium" instead of "low" | 2/3 | `gardening_site_open_task` and `follow_up_vague_feature` pass. `follow_up_no_stack_questions` keeps only one invention, a test step "verify that the preference persists across restarts"; the API constraint and the system-preference default are gone. About 2 s per rewrite instead of 1 s. Kept. |

| 8 | v4.1: engineering safeguards allowed (survives restarts, public interfaces keep working, sensible defaults); design, stack and features stay with the person or the assistant; visual work asks for a distinctive design, not a template | 5 runs: 3/5 | Dark mode follow-up passes and keeps "persists across app restarts". Gardening passes 2 of 3 and carries "full creative freedom over the design ... distinctive and memorable, not a generic template"; the third run asked 4 questions. Gym wrote "mobile app" in the role, as in earlier runs. |

The follow-up tests no longer ban "restart", "public api", "launches" or "system preference": on 2026-12-21 the person said engineering safeguards like these are welcome, and only design decisions must be left to the assistant.

Across runs 3 to 5, every case has passed at least once against the final prompt. The open weakness is follow-ups with a rich conversation: the model adds sensible-sounding requirements (saving across restarts, API limits, default values) despite the rule that names them. `follow_up_no_stack_questions` no longer bans "persist", because saving the setting in the existing store follows from the conversation ("stores its values with zustand"); it bans "restart", "launches" and "system preference" instead.

Known weak spot: when it asks questions, the model sometimes writes steps such as "review the answers", which read oddly if the questions are skipped.

### Cost

- **Request size:** about 3,050 tokens in per request with prompt v4, estimated at 4 characters a token, against about 1,900 with v3.
- **Requests per day:** Groq's free tier allows 100 requests a day for this model. That was read from its 429 message on 2026-12-21: "requests per day (RPD): Limit 100". It is the tighter limit. A full eval run uses about 30 of them.

## 2026-12-19, OpenCode

Not scored: 0 of 2 cases answered on the evening re-run (`--only spike_code_fix,code_rename`, about 71 s each).

The "Free usage limit reached" error is not a daily limit. In the same sandbox, at the same time:

- `opencode run -m opencode/big-pickle "Reply with the single word pong."` with OpenCode's built-in agent answered `pong` in a few seconds, and so did `deepseek-v4.1-flash-free`.
- The same command with `--agent enhancer` (our custom agent) got `AI_APICallError: Free usage limit reached. Free models work in OpenCode (https://opencode.ai); subscribe to OpenCode Go to keep going`. That happened even with a one-line system prompt and with the tool settings removed. OpenCode then retries without printing anything until our 45 s timeout.

So OpenCode's free gateway refuses free models for custom agents. The OpenCode backend can only fail, and with two models it costs up to about 90 s before the next backend is tried. It is not worked around here: the refusal is the provider's policy.
