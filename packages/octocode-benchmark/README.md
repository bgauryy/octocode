# Octocode benchmark

Does Octocode give an AI agent accurate, source-backed answers with less latency, fewer failed tool calls, and clean token economics once MCP tool schemas are cached in the prompt cache? This package owns Octocode's checks, standardized question sets, isolated evaluation harness, and recorded release benchmarks.

[Latest 3-way comparison (`COMPARISON.md`)](results/rounds/20.3.2-2026-12-08/COMPARISON.md) · [Release scorecard (`SCORECARD.md`)](results/rounds/20.3.2-2026-12-08/SCORECARD.md) · [Version timeline](results/README.md#version-timeline) · [Harness](harness/README.md) · [Question sets](questions/README.md)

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
| [results/README.md](results/README.md) | Version timeline, per-question [baselines](results/baselines/), and [recorded rounds](results/rounds/20.3.2-2026-12-08/COMPARISON.md) |
| [local/](local/README.md) | Pinned repository clones and commits, plus the [local flows benchmark](local/FLOWS.md) |

---

## Published `20.3.2` benchmark (`@octocodeai/octocode-mcp@20.3.2` vs `octocode-mcp@19.1.0` vs `gh` CLI)

Measured **strictly one-by-one (`jobs: 1`)** on **Claude Code `2.1.339`** (`claude-sonnet-5-5` isolated runners, blind `claude-opus-5-5` judges with reverse-order swap confirmation) in an isolated workspace outside this repository (`0` preloaded skills, `0` repository reads, warm prompt-cached MCP tool schemas with `0` cold sessions, `0` rate-limited calls, `0` timeouts, `0` empty answers).

**Bottom line:** Published **`@octocodeai/octocode-mcp@20.3.2`** (`20.3.2+705cdbab`, native SHA-256 `21da1898…049a6`) passed **`36 / 36` end-to-end CLI + MCP cases (`426 / 426` checks, `0` failed)**, is the **fastest and most reliable agent on GitHub** (`588 s` wall time, `82 s` tool time, `1.1%` failure rate — `10x` lower than `gh` CLI's `11.1%`), cuts `v19.1.0`'s cached MCP schema by **`30.3%`** despite adding 4 tools, adds only **`+$0.009`/question** over bare `gh` CLI in a warm session, and runs **`5.0x` faster with `3.0x` smaller replies and `0%` failed calls** on local repositories.

```text
Octocode v20.3.2 (12 tools) vs Octocode v19.1.0 vs gh CLI  (lower is better)

GitHub Wall Time       v20.3.2 (12) ██████████████████░░░░  588 s    (fastest; 0.84x v19)
                       gh CLI       ███████████████████░░░  614 s
                       v19.1.0 (8)  ██████████████████████  686 s

GitHub Tool Latency    v20.3.2 (12) ██████████████░░░░░░░░   82 s    (0.64x gh · 0.61x v19)
                       gh CLI       █████████████████████░  117 s
                       v19.1.0 (8)  ██████████████████████  124 s

GitHub Failed Calls    v20.3.2 (12) ██░░░░░░░░░░░░░░░░░░░░   1.1%    (1/94 · 10x safer than gh)
                       v19.1.0 (8)  ████░░░░░░░░░░░░░░░░░░   2.1%    (2/96)
                       gh CLI       ██████████████████████  11.1%    (12/108)

GitHub Output Tokens   v20.3.2 (12) ██████████████████░░░░  51.6k    (0.91x gh · 0.81x v19)
                       gh CLI       ████████████████████░░  56.3k
                       v19.1.0 (8)  ██████████████████████  63.1k

Cached MCP Prefix      gh CLI       ███░░░░░░░░░░░░░░░░░░░   4.3k    (Bash only)
                       v20 (github) █████████░░░░░░░░░░░░░  12.0k    (6 GitHub tools)
                       v20.3.2 (12) ███████████████░░░░░░░  21.3k    (-30.3% vs v19, +4 tools)
                       v19.1.0 (8)  ██████████████████████  30.5k

Local Tool Latency     v20.3.2 (12) ████░░░░░░░░░░░░░░░░░░  0.17 s   (5.0x faster median)
                       v19.1.0 (8)  ██████████████████████  1.00 s

Local Reply Payload    v20.3.2 (12) ███████░░░░░░░░░░░░░░░  48.6k    (3.0x smaller · 0.33x)
                       v19.1.0 (8)  ██████████████████████ 140.5k

Local Failed Calls     v20.3.2 (12) ░░░░░░░░░░░░░░░░░░░░░░   0.0%    (0/31 failed)
                       v19.1.0 (8)  ██████████████████████  36.8%    (21/57 failed)
```

### Key takeaways across all three agents

1. **`v20.3.2` (12 tools) is the fastest and most reliable agent on GitHub (`588 s` total wall time, `82 s` tool time, `1.1%` failure rate)** — beating both `gh` CLI (`614 s` wall, `117 s` tool time, `11.1%` failures) and `v19.1.0` (`686 s` wall, `124 s` tool time, `2.1%` failures), and producing the **fewest output tokens (`51.6k`)** and **fewest agent-turn tokens (`11.3k`)** of all three.
2. **Once MCP schemas and instructions are cached, MCP overhead is pennies (`+$0.009`/question over `gh` CLI):**
   - Even with all **12 tools** loaded, `v20.3.2`'s `21.3k` cached schema prefix + conversation re-reads add only **`+$0.19` across 30 questions** (`$0.006`/question) at `$0.10/M` cache-read pricing, while cutting `v19`'s schema footprint by **`30.3%`** despite adding 4 tools (`astSearch`, `structureSearch`, split GitHub tools). With `OCTOCODE_TOOLS_PRESET=github` (`6` tools), cached re-reads cost **`$0.17`** across 30 questions (`+$0.003`/question over `gh`).
   - The remaining `+$0.10`/question difference vs `gh` CLI is source-read text (`127.9k` vs `85.7k` reply tokens): `gh` strips context through `grep`/`sed` pipelines (suffering `11.1%` command failures), whereas `v20.3.2` returns exact numbered source windows with **`0.00%` walk-page line repeats**.
3. **Versus `v19.1.0`, `v20.3.2` (12 tools) dominates every dimension:** **`0.51x`** reply characters (`27/30` leaner) and **`0.77x`** isolated cost (**`0.71x`** warm-session cost, `25/30` cheaper) on GitHub, and **`0.33x`** reply characters, **`0.20x`** tool latency (**`5.0x` faster**), **`0%` vs `36.8%`** failed calls, and **`0.57x`** cost (**`12/12` wins**) on local code.

### 3-way GitHub research summary ([30 questions](questions/github/README.md))

| Metric | `gh` CLI (`2.96.0`) | `v19.1.0` (`8` tools) | `v20.3.2` (`12` tools) | `v20.3.2 (12)` / `v19` (`95%` CI) | `v20.3.2 (12)` / `gh` (`95%` CI) |
|---|---:|---:|---:|---:|---:|
| **Tool calls (failed)** | `108` (`12` · `11.1%`) | `96` (`2` · `2.1%`) | **`94` (`1` · `1.1%`)** | **`0.97x`** (`0.86–1.11`) | **`0.88x`** (`10x` fewer failures) |
| **Model turns** | `121` | **`105`** | `110` | `1.08x` (`0.99–1.18`) | **`0.93x`** (`0.83–1.03`) |
| **Tool latency (median / total)** | `3.82 s` / `117 s` | `3.66 s` / `124 s` | **`2.41 s` / `82 s`** | **`0.61x`** (`27/30` faster) | **`0.64x`** (`24/30` faster) |
| **Wall time (median / total)** | `18.75 s` / `614 s` | `22.00 s` / `686 s` | **`18.65 s` / `588 s`** | **`0.84x`** (`23/30` faster) | **`0.96x`** (`17/30` faster) |
| **First-call cached prefix (`$0.10/M`)** | **`4,259` tok** | `30,514` tok | `21,281` tok (`11,964` on `github` 6) | **`0.70x`** (`-30.3%` schema) | `0` cold sessions across all runs |
| **Reply characters (median / total)** | **`4,425` / `187.6k`** | `11,583` / `463.8k` | `5,555` / `266.3k` | **`0.51x`** (`27/30` smaller) | `1.41x` (`v19` was `2.75x`) |
| **New input tokens (replies / turns)** | **`137.3k`** (`85.7k` / `16.3k`) | `274.7k` (`219.0k` / `12.0k`) | `201.3k` (`127.9k` / **`11.3k`**) | **`0.75x`** (`24/30` lower) | `1.46x` (`-30.6%` turn tokens) |
| **Cached re-read tokens (`$0.10/M`)** | **`742.7k`** (`$0.07`) | `3.51M` (`$0.35`) | `2.64M` (`$0.26`) | **`0.78x`** (`23/30` lower) | `3.79x` (`+$0.19` across 30 q) |
| **Output tokens (`$10.00/M`)** | `56,307` (`$0.56`) | `63,145` (`$0.63`) | **`51,625` (`$0.52`)** | **`0.81x`** (`24/30` lower) | **`0.91x`** (`19/30` lower) |
| **Isolated / Warm-session cost** | **`$1.19` / `$1.19`** | `$2.08` / `$2.08` | `$1.58` / **`$1.48`** | **`0.77x` / `0.71x`** (`25/30`) | `1.35x` / **`1.24x`** (`+$0.009`/q) |

On [multi-tool GitHub workflows](questions/workflows/README.md) ([Click release range](questions/workflows/W2.md), [Vite `server.warmup` history](questions/workflows/W3.md), [Pallets Python floors](questions/workflows/W4.md), [Go `http.Server.Shutdown` trace](questions/workflows/W5.md)), `v20.3.2` (`github` preset) scored **`9.25 / 10` vs `gh` CLI's `9.13 / 10`** (blind `claude-opus-5-5` with swap confirmation), with **`0` failed calls (`0 / 11`) vs `gh`'s `23.5%` (`4 / 17`)**, **`20.4%` faster wall time** (`63.8 s` vs `80.2 s`), and fewer turns (`13` vs `17`).

### Local code on disk summary ([local-core questions](questions/local-core/README.md), 12 paired questions)

| Metric | `v19.1.0` (`8` tools) | `v20.3.2` (`12` tools) | Paired `v20.3.2` / `v19` (`95%` CI) | `v20.3.2` wins |
|---|---:|---:|---:|---:|
| **Tool calls (failed)** | `57` (`21` · **`36.8%`**) | **`31` (`0` · `0.0%`)** | **`0.53x`** (`0.38–0.69`) | **`10 / 12`** (`0` losses) |
| **Tool latency (median / total)** | `1.00 s` / `17 s` | **`0.17 s` / `3 s`** | **`0.20x`** (**`5.0x` faster**) | **`11 / 12`** |
| **Wall time (median / total)** | `19.4 s` / `264 s` | **`11.9 s` / `155 s`** | **`0.62x`** (`0.51–0.74`) | **`11 / 12`** |
| **Reply characters** | `140,485` | **`48,605`** | **`0.33x`** (**`3.0x` smaller**) | **`11 / 12`** |
| **New input / Cached / Output** | `98.6k` / `1.83M` / `23.0k` | **`53.3k` / `817k` / `13.3k`** | **`0.61x` / `0.45x` / `0.61x`** | **`11–12 / 12`** |
| **Model cost** | `$0.81` | **`$0.43`** | **`0.57x`** (`0.44–0.70`) | **`12 / 12`** |

[Full per-question ledger, blind scores & cached-MCP surface breakdown (`COMPARISON.md`)](results/rounds/20.3.2-2026-12-08/COMPARISON.md) · [Release scorecard & 426-check E2E receipt (`SCORECARD.md`)](results/rounds/20.3.2-2026-12-08/SCORECARD.md)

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
