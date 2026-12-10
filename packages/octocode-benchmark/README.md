# Octocode benchmark

Does Octocode give an AI agent accurate, source-backed answers with less latency, fewer failed tool calls, and clean token economics once MCP tool schemas are cached in the prompt cache? This package owns Octocode's checks, standardized question sets, isolated evaluation harness, and recorded release benchmarks.

[Latest 3-way comparison (`COMPARISON.md`)](results/rounds/20.4.0-2026-12-10/COMPARISON.md) · [Release scorecard (`SCORECARD.md`)](results/rounds/20.4.0-2026-12-10/SCORECARD.md) · [Version timeline](results/README.md#version-timeline) · [Harness](harness/README.md) · [Question sets](questions/README.md)

| Doc | What it owns |
|---|---|
| [CHECKS.md](CHECKS.md) | End-to-end, per-tool, workflow, security, and skill checks across CLI and MCP |
| [METHOD.md](METHOD.md) | Benchmark methodology: arms, strict isolation, warm prompt-cache accounting, blind swap judging, paired geometric-mean aggregation |
| [harness/](harness/README.md) | Repeatable research-round harness: `dev.mjs bench run`, `judge`, `analyze`, and `replay` |
| [COMPARISONS.md](COMPARISONS.md) | Each Octocode tool and workflow against its expert alternative (`rg`, `ast-grep`, `gh`, registries, OSV) |
| [briefs/](briefs/) | Standardized briefs handed to [runners](briefs/runner.md), [blind judges](briefs/judge.md), [arms](briefs/arms/), [independent raters](briefs/independent-raters.md), and the [scorecard](briefs/SCORECARD.md) |
| [questions/](questions/README.md) | Standardized capability questions for all 17 tools, plus the [30 GitHub questions](questions/github/README.md), [30 local disk questions](questions/local-core/README.md), and [multi-tool workflows](questions/workflows/README.md) |
| [RATINGS.md](RATINGS.md) | 1–10 tool rubric, weighted dimensions, correctness/completeness gates, and 12-dimension agent-experience rubric |
| [TESTING_ENV.md](TESTING_ENV.md) | Isolation rules: one fresh agent per question and arm, strict allowlists, pinned release binary, clean Octocode home, pinned clones |
| [SKILLS.md](SKILLS.md) | Skill activation and workflow evaluation, paired with [questions/skills](questions/skills/README.md) |
| [BROWSER.md](BROWSER.md) | Behavioral checks for `@octocodeai/octocode-browser-tools` |
| [results/README.md](results/README.md) | Version timeline, per-question [baselines](results/baselines/), and [recorded rounds](results/rounds/20.4.0-2026-12-10/COMPARISON.md) |
| [local/](local/README.md) | Pinned repository clones and commits, plus the [local flows benchmark](local/FLOWS.md) |

---

## Local `20.4.0` release benchmark (`20.4.0+8cb37349` vs reused `octocode-mcp@19.1.0` & `gh` CLI)

Measured **strictly one-by-one (`jobs: 1`, `warmup: true`)** in an isolated workspace outside this repository (`~/octocode-bench-20261210/`): local `v20.4.0+8cb37349` ran on **Claude Code `2.1.341`** (`102` new `claude-sonnet-5-5` runs; `0` cold sessions, `0` rate limits, `0` timeouts; `1` `end_turn` `noAnswer` on `wf-W10`), blind-judged with fresh `claude-opus-5-5` (`first` + `swap`) against the reused `v19.1.0` and read-only `gh` CLI `2.96.0` baselines recorded on **Claude Code `2.1.339`** (`2026-12-08`). *(Because host versions differ, cost and turn ratios across hosts are not directly comparable.)*

**Bottom line:** Local **`@octocodeai/octocode-mcp` `20.4.0+8cb37349`** (`profile: release`, native SHA-256 `e88722bb…b203a`) passed **`36 / 36` end-to-end CLI + MCP cases (`426 / 426` checks, `0` failed)** and **`27 / 27` skills (`0` errors, `0` warnings)**, beat `v19.1.0` **`9.76` vs `8.55` across all 68 questions** (`60/68` tens, `23W–44T–1L`, **`310` right & `0` wrong atomic facts** vs `256` right & `11` wrong; `33/43` vs `16/43` all-right answers, **`$0.146` vs `$0.178` per all-right**), swept all **30 local-disk questions with a perfect `10.00 / 10` (`30/30` tens, `0.0%` [`0/95`] vs `35.6%` [`48/135`] failed calls, `3.5x` faster median tool latency, `$1.77` vs `$1.94`)**, and beat both `gh` CLI and `v19.1.0` in simultaneous **3-way GitHub blind grading** (**`9.85`** vs `gh` `8.58` vs `v19` `7.68`, **`12W–16T–0L` vs `gh`**, **`19W–10T–0L` vs `v19`**, **`267` right & `0` wrong facts**; `github` 6-tool preset scored **`9.90 / 10`** across 34 GitHub + workflow questions with **`0.5%` [`1/204`] failed calls vs `gh`'s `12.8%`**).

```text
Octocode v20.4.0 (local release, CC 2.1.341) vs Octocode v19.1.0 & gh CLI (CC 2.1.339)

68-Question Blind Score   v20.4.0 (12) ██████████████████████  9.76/10  (60/68 tens · 0 wrong facts)
(higher is better)        v19.1.0 (8)  ███████████████████░░░  8.55/10  (11 wrong facts)

30-Local Blind Score      v20.4.0 (12) ██████████████████████ 10.00/10  (30/30 PERFECT 10/10!)
(higher is better)        v19.1.0 (8)  ████████████████████░░  9.32/10  (5 wrong facts)

3-Way GitHub Score (30q)  v20.4.0 (12) ██████████████████████  9.85/10  (12W-0L vs gh · 19W-0L vs v19)
(higher is better)        gh CLI       ███████████████████░░░  8.58/10
                          v19.1.0 (8)  █████████████████░░░░░  7.68/10

GitHub Right Facts (30q)  v20.4.0 (12) ██████████████████████  267      (0 wrong · 20/30 all-right)
(3-way blind, higher)     gh CLI       ███████████████████░░░  237      (3 wrong · 10/30 all-right)
                          v19.1.0 (8)  ██████████████████░░░░  220      (5 wrong · 5/30 all-right)

Local Failed Calls (30q)  v20.4.0 (12) ░░░░░░░░░░░░░░░░░░░░░░   0.0%    (0/95 failed!)
(lower is better)         v19.1.0 (8)  ██████████████████████  35.6%    (48/135 failed)

GitHub Failed Calls (34)  v20 (gh 6)   █░░░░░░░░░░░░░░░░░░░░░   0.5%    (1/204 · 25x safer than gh)
(lower is better)         v20.4.0 (12) ████░░░░░░░░░░░░░░░░░░   2.2%    (5/226)
                          gh CLI       ██████████████████████  12.8%    (16/125)

Local Median Tool Time    v20.4.0 (12) ██████░░░░░░░░░░░░░░░░  0.30 s   (3.5x faster median)
(lower is better)         v19.1.0 (8)  ██████████████████████  1.05 s

Local Wall Time (30q)     v20.4.0 (12) ████████████████████░░  554 s    (faster wall time)
(lower is better)         v19.1.0 (8)  ██████████████████████  598 s

Local Model Cost (30q)    v20.4.0 (12) ████████████████████░░  $1.77    (0.88x · cheaper despite CC 2.1.341)
(lower is better)         v19.1.0 (8)  ██████████████████████  $1.94

Cost / All-Right (68q)    v20.4.0 (12) ██████████████████░░░░  $0.146   (33/43 all-right)
(lower is better)         v19.1.0 (8)  ██████████████████████  $0.178   (16/43 all-right)

Cached MCP Prefix         gh CLI       ███░░░░░░░░░░░░░░░░░░░   4.3k    (Bash only)
(lower is better)         v20 (github) █████████░░░░░░░░░░░░░  12.0k    (6 GitHub tools)
                          v20.4.0 (12) ███████████████░░░░░░░  21.3k    (-30.2% vs v19, +4 tools)
                          v19.1.0 (8)  ██████████████████████  30.5k

Local Tokens Excl. Cache  v20.4.0 (12) ██████████████████████ 291.9k    (cached re-reads: 2.50M, -41.7%)
(new + output, 30q)       v19.1.0 (8)  ██████████████████████ 291.9k    (cached re-reads: 4.30M)

GitHub Tokens Excl. Cache gh CLI       ██████░░░░░░░░░░░░░░░░ 193.6k    (CC 2.1.339)
(new + output, 30q)*      v19.1.0 (8)  ███████████░░░░░░░░░░░ 337.9k    (CC 2.1.339)
                          v20 (gh 6)   █████████████████████░ 670.8k    (CC 2.1.341)
                          v20.4.0 (12) ██████████████████████ 697.5k    (CC 2.1.341)
```
*\*Cross-host token and cost ratios (`CC 2.1.341` vs `CC 2.1.339`) are not directly comparable.*

[Full per-question ledger, blind scores & cached-MCP surface breakdown (`COMPARISON.md`)](results/rounds/20.4.0-2026-12-10/COMPARISON.md) · [Release scorecard & 426-check E2E receipt (`SCORECARD.md`)](results/rounds/20.4.0-2026-12-10/SCORECARD.md)

---

## Run a round

```mermaid
flowchart LR
  P["Pick comparison & question set"] --> B["Pin release binary; preflight every arm"]
  B --> R["Fresh isolated agent per question (jobs: 1, warmup: true)"]
  R --> J["Blind Opus judge; reverse-order swap on >=2-pt gaps"]
  J --> A["Aggregate paired ratios & cached-MCP ledger"]
  A --> W["Publish COMPARISON.md & SCORECARD.md"]
```

1. **Pick** the comparison from [COMPARISONS.md](COMPARISONS.md) and the question set from [questions/](questions/README.md).
2. **Pin** the published release binary, record its `--version --json` (`profile: "release"`) and SHA-256, and run `--dry-run` preflight.
3. **Execute, judge, and analyze** with the [harness](harness/README.md) (`dev.mjs bench run`, `judge first`, `judge swap`, `analyze`), serialized 1-by-1 (`jobs: 1`) under `caffeinate -i` with `warmup: true` so MCP tool schemas start warm in the prompt cache.
4. **Verify** every tool and surface with `dev.mjs e2e --tier all --bin <pin>` and [CHECKS.md](CHECKS.md), then publish `COMPARISON.md` and `SCORECARD.md` under `results/rounds/<version>-<date>/`.

## Rate each tool

Use [one question file per tool](questions/tools/README.md), the CLI/MCP parity rules in [CHECKS.md](CHECKS.md), and the [1–10 rubric](RATINGS.md). Rate every tool separately, including `graphBuild` and `graphQuery`.

## Layout and verification

From the monorepo root, `node skills-dev/octocode-dev/scripts/dev.mjs docs:verify` verifies all benchmark links and `node skills-dev/octocode-dev/scripts/dev.mjs bench test` runs the 71 harness unit tests.
