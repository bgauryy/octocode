# Results index

The version timeline of Octocode's benchmark and the index of recorded rounds for **`@octocodeai/octocode-mcp`**. New rounds follow [METHOD.md](../METHOD.md) and [TESTING_ENV.md](../TESTING_ENV.md).

## Version timeline

Newest first.

| Version | Date | Compared with | Round | Headline |
|---|---|---|---|---|
| **`@octocodeai/octocode-mcp` `20.4.0` (fixed tree) + `clasify` + browser tools** | `2026-12-16` | fixed v20 without them and `gh` CLI (answers reused) | **[30 GitHub questions, clasify and browser offered](rounds/20.4.0-2026-12-16/GITHUB-30-CLASIFY-BROWSER.md)** | **0 `clasify` and 0 browser calls in 40 sessions**, 10 of them told when to use them. **Quality unchanged:** 9.67 vs 9.70 (−0.03, interval includes zero). **Cost +24%:** $2.93 vs $2.36, the fixed prompt part 10,888 → 20,618 tokens. A scout run on the 15 largest reads cost 3.1× the characters the agent read (same scope 1.09×) |
| **`@octocodeai/octocode-mcp` `20.4.0` (fixed tree)** | `2026-12-16` | pinned `20.4.0+02fdadc6`, `octocode-mcp@19.1.0` and `gh` CLI (answers reused) | **[30 GitHub questions, v20 only](rounds/20.4.0-2026-12-16/GITHUB-30-FIXED.md)** | Only v20 ran; two blind judges on every question. **Quality, no arm ahead:** fixed v20 9.63, pinned v20 9.43 (+0.20, interval includes zero), `gh` 9.72, v19 9.47. Q28 and Q20 gains trace to fixes O3 and O1; explicit citations 196 → 315, quoted code found 68% → 79%. Cost $2.36 vs $2.26 |
| **`@octocodeai/octocode-mcp` `20.4.0`** | `2026-12-16` | `octocode-mcp@19.1.0` and `gh` CLI | **[30 GitHub questions](rounds/20.4.0-2026-12-16/GITHUB-30.md)** | One pass at `--effort high`, build `20.4.0+02fdadc6`. **Quality, no arm ahead:** `gh` 9.63, v19 9.57, v20 9.47 (every interval includes 0); depth v20 4.73 vs v19 4.40. **Cost:** `gh` **$1.88**, v20 $2.26, v19 $3.27. Q20 and likely Q28 traced to Octocode replies (unnumbered MCP lines; an empty search that claimed complete coverage); both fixed the same day. |
| **`@octocodeai/octocode-mcp` `20.4.0`** | `2026-12-13` | Lean `gh` CLI | **[Seven GitHub tools and ten tasks](rounds/20.4.0-2026-12-13/GH-LEAN.md)** · [Blind pilot and projections](rounds/20.4.0-2026-12-13/AGENT-EFFICIENCY.md) | Manual live check. Both found the requested facts. Octocode shortened the commands, gh returned less text. |
| **`@octocodeai/octocode-mcp` `20.4.0`** | `2026-12-12` | Itself before that day's fixes, `octocode-mcp@19.1.0` and `gh` CLI | **[30 GitHub questions](rounds/20.4.0-2026-12-12/GITHUB-30.md)** | One pass at `--effort high`. **v20 after the fixes against before:** quality 9.70 vs 9.63 (a tie), false statements 0 vs 2, cost $2.18 vs $2.22. **Morning, three arms judged together:** `gh` 9.73 at **$1.91**, v19 9.60 at $3.30, v20 9.60 at $2.22. 87% of v20's tokens are cache reads and 11% of its cost. |
| **`@octocodeai/octocode-mcp` `20.4.0`** | `2026-12-12` | `octocode-mcp@19.1.0` and `gh` CLI, side by side | **[Comparison](rounds/20.4.0-2026-12-12/COMPARISON.md)** | 10 GitHub questions, one pass. **Quality about equal:** v20 9.0, v19 9.1, `gh` 9.1; v20 lost one question to both and beat v19 on one. **Cost:** v20 $0.46, v19 $0.56, `gh` **$0.38** (v20 0.82× v19, 1.23× `gh` per question). The model thought about 95% less than on `2026-12-10`, so costs of the two rounds are not comparable. Against the `2026-12-10` build: first-call prompt 23,277 → 21,564 tokens, 0 evidence lost over 325 replayed calls. |
| **`@octocodeai/octocode-mcp` `20.4.0`** | `2026-12-10` | `octocode-mcp@19.1.0` and `gh` CLI, same host (Claude Code `2.1.341`) | **[Comparison](rounds/20.4.0-2026-12-10/COMPARISON.md)** · **[Scorecard](rounds/20.4.0-2026-12-10/SCORECARD.md)** | No arm won a question; v20 stated 0 wrong facts. **Quality, all three judged together (34):** v20 **9.71**, `gh` 9.69, v19 9.60; **all 68, v20 vs v19:** **9.85** vs 9.79. **30 GitHub:** `github` preset **$3.53** vs `gh` $3.73 and v19 $6.11; 142 model calls vs 173 and 188; 167 tool calls with 0 failed vs 327 with 11. **30 local:** **$1.69** vs v19 $5.99, 0 of 89 failed calls vs 53 of 271, 0.19 s median tool call vs 4.76 s. `gh` counts fewer total tokens (2.95M vs 3.49M) only through cheaper cache re-reads of its one-tool prefix; a second run vs the same `gh` answers gave 0.95× cost, 0.84× model calls, 0.52× tool calls. `clasify`: 0 calls when offered, 1 in 34 questions when instructed; quality tied. **Execution:** startup 599 → 106 ms as installed, memory at rest 80 → 27 MB, `lspSearch` references 1.6 → 0.6 s and 737 → 206 MB ([execution benchmark](rounds/20.4.0-2026-12-10/EXECUTION.md)). |

## Per-question baselines (tracked)

| File | What it holds |
|---|---|
| [baselines/github30.md](baselines/github30.md) | Per-question GitHub score, model calls, tokens and cost for v20 (`github` preset), v20 (12 tools), `gh` CLI and v19, same host |
| [baselines/local-core30.md](baselines/local-core30.md) | Per-question local score, model calls, failed calls, tokens and cost for v20 (12 tools) and v19, same host |
| [baselines/release-notes-v18-v20.md](baselines/release-notes-v18-v20.md) | Tool rename map across major versions (`v18` / `v19` → `v20`) |

The server's cost per tool call, v19 → v20, is in [V20.md](../../../docs/V20.md#cost-per-tool-call).

## Rounds (tracked)

- **[`20.4.0` fixed tree with `clasify` and the browser tools offered (`2026-12-16`)](rounds/20.4.0-2026-12-16/GITHUB-30-CLASIFY-BROWSER.md)**: tool use, quality and cost when the two toolsets are listed or recommended, and a scout measurement on the largest reads.
- **[`20.4.0` fixed tree on 30 GitHub questions, v20 only (`2026-12-16`)](rounds/20.4.0-2026-12-16/GITHUB-30-FIXED.md)**: the fixed build against the pinned build, `gh` and v19 (answers reused), two judges on every question, citation accuracy by script and a blinding check.
- **[`20.4.0` on 30 GitHub questions against `v19.1.0` and `gh` CLI (`2026-12-16`)](rounds/20.4.0-2026-12-16/GITHUB-30.md)**: quality and cost of the three arms, the five widest gaps and their causes, the change from `2026-12-12`, the defects the round found, and its limits.
- **[`20.4.0` on 30 GitHub questions, before and after its fixes (`2026-12-12`)](rounds/20.4.0-2026-12-12/GITHUB-30.md)**: quality, cost by token class for v20, v19 and `gh`, what the cached instructions and schemas cost, and the per-question table.
- **[`20.4.0` against `v19.1.0` and `gh` CLI, 10 GitHub questions side by side (`2026-12-12`)](rounds/20.4.0-2026-12-12/COMPARISON.md)**: per-question quality and cost, what cost v20, why the result differs from `2026-12-10`, and the two v20 builds compared without a model.
- **[`20.4.0` comparison against `v19.1.0` and `gh` CLI (`2026-12-10`)](rounds/20.4.0-2026-12-10/COMPARISON.md)**, **[execution benchmark](rounds/20.4.0-2026-12-10/EXECUTION.md)**, **[localSearch vs rg](rounds/20.4.0-2026-12-10/LOCALSEARCH-VS-RG.md)** and **[scorecard](rounds/20.4.0-2026-12-10/SCORECARD.md)**: answer quality, reliability, speed, tokens and cost, why `gh` counts fewer tokens, `clasify` rounds, the token-reduction candidate, server cost per call, and end-to-end checks.
