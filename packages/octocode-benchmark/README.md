# Octocode benchmark

Does Octocode give an AI agent accurate, source-backed answers with less latency, fewer failed tool calls, and clean token economics once MCP tool schemas are cached in the prompt cache? This package owns Octocode's checks, its question sets, the method for a benchmark round and the recorded rounds. An agent runs and judges them; there is no harness.

[Latest (2026-12-12, 30 GitHub questions)](results/rounds/20.4.0-2026-12-12/GITHUB-30.md) · [10 questions side by side (2026-12-12)](results/rounds/20.4.0-2026-12-12/COMPARISON.md) · [Full comparison (2026-12-10)](results/rounds/20.4.0-2026-12-10/COMPARISON.md) · [Release scorecard (`SCORECARD.md`)](results/rounds/20.4.0-2026-12-10/SCORECARD.md) · [Version timeline](results/README.md#version-timeline) · [Question sets](questions/README.md)

| Doc | What it owns |
|---|---|
| [CHECKS.md](CHECKS.md) | End-to-end, per-tool, workflow, security, and skill checks across CLI and MCP |
| [METHOD.md](METHOD.md) | How a round runs: an isolated agent, one toolset, a question; then a blind read and the reason behind each gap |
| [COMPARISONS.md](COMPARISONS.md) | Each Octocode tool and workflow against its expert alternative (`rg`, `ast-grep`, `gh`, registries, OSV) |
| [briefs/](briefs/) | Standardized briefs handed to [runners](briefs/runner.md), [blind judges](briefs/judge.md), [arms](briefs/arms/), [independent raters](briefs/independent-raters.md), and the [scorecard](briefs/SCORECARD.md) |
| [questions/](questions/README.md) | Standardized capability questions for all 16 tools, plus the [30 GitHub questions](questions/github/README.md), [30 local disk questions](questions/local-core/README.md), and [multi-tool workflows](questions/workflows/README.md) |
| [RATINGS.md](RATINGS.md) | 1–10 tool rubric, weighted dimensions, correctness/completeness gates, and 12-dimension agent-experience rubric |
| [TESTING_ENV.md](TESTING_ENV.md) | Isolation rules: one fresh agent per question and arm, strict allowlists, pinned release binary, clean Octocode home, pinned clones |
| [SKILLS.md](SKILLS.md) | Skill activation and workflow evaluation, paired with [questions/skills](questions/skills/README.md) |
| [BROWSER.md](BROWSER.md) | Behavioral checks for `@octocodeai/octocode-browser-tools` |
| [results/README.md](results/README.md) | Version timeline, per-question [baselines](results/baselines/), and [recorded rounds](results/rounds/20.4.0-2026-12-10/COMPARISON.md) |
| [local/](local/README.md) | Pinned repository clones and commits, plus the [local flows benchmark](local/FLOWS.md) |

---

## Latest: 30 GitHub questions (`2026-12-12`)

| One pass, `--effort high` | `gh` CLI | v19 | v20 before its fixes | **v20 after them** |
|---|---:|---:|---:|---:|
| Quality, three answers judged together | **9.73** | 9.60 | 9.60 | |
| Quality, v20 before and after judged together | | | 9.63 | **9.70** |
| Questions with a false statement | 2 | **0** | 2 | **0** |
| Cost | **$1.91** | $3.30 | $2.22 | $2.18 |
| Tool calls | 204 | 169 | 152 | **138** |
| Total tokens (share read from the cache) | **1.51M** (79%) | 4.13M (86%) | 2.60M (86%) | 2.73M (87%) |

Quality is a tie between the v20 builds. Cached reads are 87% of v20's tokens and 11% of its cost, so compare cost, not
total tokens. [Full round](results/rounds/20.4.0-2026-12-12/GITHUB-30.md)

## 10 GitHub questions side by side (`2026-12-12`)

| | v20 (`github` preset) | v19 | `gh` CLI |
|---|---:|---:|---:|
| Quality (0–10) | 9.0 | 9.1 | 9.1 |
| Cost | $0.46 | $0.56 | **$0.38** |
| Tool calls (failed) | 40 (2) | 39 (0) | 46 (9) |

Quality was about equal: v20 lost one question to both others and beat v19 on one. v20 cost 0.82× of v19 and 1.23× of `gh` per question, in one pass. The model spent about 95% less on thinking
than on 2026-12-10, so costs of the two rounds are not comparable. [Comparison](results/rounds/20.4.0-2026-12-12/COMPARISON.md)

## `20.4.0` release benchmark (`2026-12-10`)

**Setup:**
- v20 (`20.4.0+49f2e3c1`), the `gh` CLI and `octocode-mcp@19.1.0` answered the same 30 GitHub questions, 30 local code questions and 8 workflows.
- All on one Claude Code host (`2.1.341`) with `claude-sonnet-5-5`, one isolated session at a time.
- A blind `claude-opus-5-5` judge graded every answer in both orders.

**Result:**
- **Quality:** no arm won a single question, and v20 stated 0 wrong facts.
  - All three judged together on 30 GitHub questions and 4 workflows: v20 **9.71**, `gh` 9.69, v19 9.60. Answers scored 10: 24, 24 and 22 of 34.
  - v20 against v19 on all 68 questions: **9.85** against 9.79 (59 and 54 scored 10).
- **GitHub cost:** the `github` preset cost **$3.53** against `gh` $3.73 and v19 $6.11, with 142 model calls against 173 and 188, and 0 failed tool calls against 11 and 4.
- **Local code:** **$1.69** against v19 $5.99, with 0 failed calls against 53 and a 0.19 s median tool call against 4.76 s.
- **Total tokens:** `gh` counts fewer (2.95M against 3.49M) because the host re-reads its one-tool prefix on every model call, at $0.10 per million.
- **Second run:** v20 against the same `gh` answers gave 0.95× the cost, 0.84× the model calls and 0.52× the tool calls, with all 30 tied.
- **`clasify`:** agents made 0 calls when it was offered, and 1 call in 34 questions when the prompt asked for it.
- **Execution, v20 vs v19:** startup 599 → 106 ms as installed, memory at rest 80 → 27 MB, 2 processes against 1 (the Node launcher and the engine). A first `localSearch` takes 739 → 21 ms.

[Full comparison](results/rounds/20.4.0-2026-12-10/COMPARISON.md) · [execution benchmark](results/rounds/20.4.0-2026-12-10/EXECUTION.md) · [localSearch vs rg](results/rounds/20.4.0-2026-12-10/LOCALSEARCH-VS-RG.md) · [scorecard](results/rounds/20.4.0-2026-12-10/SCORECARD.md) · [GitHub ledger](results/baselines/github30.md) · [local ledger](results/baselines/local-core30.md)

---

## Run a round

```mermaid
flowchart LR
  Q["Question to settle, and a question set"] --> T["Try each arm once; read the transcript"]
  T --> R["A fresh isolated agent per question, one arm after the other"]
  R --> J["A blind judge reads the answers"]
  J --> W["Read why, then report"]
```

Each session gets one toolset (an MCP server or the `gh` CLI) and one question, and calls the live GitHub API. The
command, the judging and the few rules that always hold are in [METHOD.md](METHOD.md); isolation is in
[TESTING_ENV.md](TESTING_ENV.md).

## Rate each tool

Use [one question file per tool](questions/tools/README.md), the CLI/MCP parity rules in [CHECKS.md](CHECKS.md), and the [1–10 rubric](RATINGS.md). Rate every tool separately, including `graphBuild` and `graphQuery`.

## Verify the docs

`node skills-dev/octocode-dev/scripts/dev.mjs docs:verify`, from the repository root, checks every link here.
