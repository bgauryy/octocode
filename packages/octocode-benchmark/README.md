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

Measured **strictly one-by-one (`jobs: 1`)** on **Claude Code `2.1.339`** (`claude-sonnet-5-5` isolated runners, blind `claude-opus-5-5` judges with reverse-order swap confirmation across all **306** runs) in an isolated workspace outside this repository (`0` preloaded skills, `0` repository reads, warm prompt-cached MCP tool schemas with `0` cold sessions, `0` rate-limited calls, `0` timeouts, `0` empty answers).

**Bottom line:** Published **`@octocodeai/octocode-mcp@20.3.2`** (`20.3.2+705cdbab`, native SHA-256 `21da1898…049a6`) passed **`36 / 36` end-to-end CLI + MCP cases (`426 / 426` checks, `0` failed)**, beat `v19.1.0` **`9.43` vs `8.77` blind quality (`13W–55T–0L`, `0` wrong atomic facts across all 68 questions)** at **`0.65x` cost** (`61/68` cheaper), is the **fastest, `10x` safer, and most factually accurate agent on GitHub** (`242` right facts & `0` wrong vs `gh` `234` right & `3` wrong and `v19` `220` right & `4` wrong; `588 s` wall time, `82 s` tool time, `1.1%` failed calls vs `gh` `11.1%`), shrinks `v19.1.0`'s cached MCP schema by **`30.3%`** despite adding 4 tools, adds only **`+$0.009`/question** over bare `gh` CLI in a warm session, and sweeps all **30 local-disk questions** (**`9.97 / 10` blind score**, **`7.1x` faster tools**, **`3.0x` smaller replies**, **`1.4%` vs `35.6%` failed calls**, **`0.55x` cost — `30 / 30` wins**) plus **`10.00 / 10`** on local workflows.

```text
Octocode v20.3.2 (12 tools) vs Octocode v19.1.0 vs gh CLI

68-Question Blind Score  v20.3.2 (12) █████████████████████░  9.43/10  (13W-55T-0L · 0 wrong facts)
(higher is better)       v19.1.0 (8)  ███████████████████░░░  8.77/10  (10 wrong facts)

30-Local Blind Score     v20.3.2 (12) ██████████████████████  9.97/10  (29/30 scored 10/10)
(higher is better)       v19.1.0 (8)  ████████████████████░░  9.40/10

GitHub Right Facts (30q) v20.3.2 (12) ██████████████████████  242      (0 wrong · most accurate)
(3-way blind, higher)    gh CLI       █████████████████████░  234      (3 wrong)
                         v19.1.0 (8)  ████████████████████░░  220      (4 wrong)

GitHub Wall Time         v20.3.2 (12) ██████████████████░░░░  588 s    (fastest; 0.84x v19)
(lower is better)        gh CLI       ███████████████████░░░  614 s
                         v19.1.0 (8)  ██████████████████████  686 s

GitHub Tool Latency      v20.3.2 (12) ██████████████░░░░░░░░   82 s    (0.64x gh · 0.61x v19)
(lower is better)        gh CLI       █████████████████████░  117 s
                         v19.1.0 (8)  ██████████████████████  124 s

GitHub Failed Calls      v20.3.2 (12) ██░░░░░░░░░░░░░░░░░░░░   1.1%    (1/94 · 10x safer than gh)
(lower is better)        v19.1.0 (8)  ████░░░░░░░░░░░░░░░░░░   2.1%    (2/96)
                         gh CLI       ██████████████████████  11.1%    (12/108)

Cached MCP Prefix        gh CLI       ███░░░░░░░░░░░░░░░░░░░   4.3k    (Bash only)
(lower is better)        v20 (github) █████████░░░░░░░░░░░░░  12.0k    (6 GitHub tools)
                         v20.3.2 (12) ███████████████░░░░░░░  21.3k    (-30.3% vs v19, +4 tools)
                         v19.1.0 (8)  ██████████████████████  30.5k

Local Tool Time (30q)    v20.3.2 (12) ██░░░░░░░░░░░░░░░░░░░░    6 s    (7.1x faster · 0.14x, 29/30)
(lower is better)        v19.1.0 (8)  ██████████████████████   56 s

Local Reply Chars (30q)  v20.3.2 (12) ████████░░░░░░░░░░░░░░ 121.5k    (3.0x smaller · 0.33x, 29/30)
(lower is better)        v19.1.0 (8)  ██████████████████████ 335.9k

Local Model Cost (30q)   v20.3.2 (12) ████████████░░░░░░░░░░  $1.06    (0.55x · cheaper on 30/30!)
(lower is better)        v19.1.0 (8)  ██████████████████████  $1.94
```

### Key takeaways across all three agents

1. **`v20.3.2` (12 tools) is the fastest, most reliable, and most factually accurate agent on GitHub (`588 s` wall time, `82 s` tool time, `1.1%` failures, `242` right facts & `0` wrong)** — beating `gh` CLI (`614 s` wall, `117 s` tool time, `11.1%` failures, `234` right & `3` wrong) and `v19.1.0` (`686 s` wall, `124 s` tool time, `2.1%` failures, `220` right & `4` wrong), tying `gh` CLI on 3-way blind score (`8.73` vs `8.77`, `27/30` tied) while beating `v19.1.0` (`7.95`) by **`+0.78` points (`6W–24T–0L`)**, and generating the **fewest output tokens (`51.6k`)** and **fewest agent-turn tokens (`11.3k`)** of all three.
2. **Once MCP schemas and instructions are cached, MCP overhead is pennies (`+$0.009`/question over `gh` CLI):**
   - Even with all **12 tools** loaded, `v20.3.2`'s `21.3k` cached schema prefix + conversation re-reads add only **`+$0.19` across 30 questions** (`$0.006`/question) at `$0.10/M` cache-read pricing, while cutting `v19`'s schema footprint by **`30.3%`** despite adding 4 tools (`astSearch`, `structureSearch`, split GitHub tools). With `OCTOCODE_TOOLS_PRESET=github` (`6` tools), cached re-reads cost **`$0.17`** across 30 questions (`+$0.003`/question over `gh`).
   - The remaining difference vs `gh` CLI is source-read text (`127.9k` vs `85.7k` reply tokens): `gh` strips context through `grep`/`sed` pipelines (suffering `11.1%` command failures), whereas `v20.3.2` returns exact numbered source windows with **`0.00%` walk-page line repeats**.
3. **Across all 68 questions (`30` GitHub + `30` Local + `8` Workflows), `v20.3.2` (12 tools) dominates `v19.1.0` on every dimension:** **`9.43` vs `8.77` blind quality (`13W–55T–0L`, `0` wrong facts vs `10` wrong)**, **`0.31x` tool latency (`63/68` faster)**, **`0.41x` reply characters (`63/68` smaller)**, **`2.9%` vs `20.9%` failed calls**, and **`0.65x` cost (`$3.20` vs `$5.04`, `61/68` cheaper)** — including **`9.97 / 10` quality**, **`0.14x` tool latency (`7.1x` faster)**, and **`0.55x` cost (`30/30` wins)** across all 30 local questions plus **`10.00 / 10`** on local workflows.

### 3-way GitHub research summary ([30 questions](questions/github/README.md), simultaneous 3-way blind grading)

| Metric | `gh` CLI (`2.96.0`) | `v19.1.0` (`8` tools) | `v20.3.2` (`12` tools) | `v20.3.2 (12)` / `v19` (`95%` CI) | `v20.3.2 (12)` / `gh` (`95%` CI) |
|---|---:|---:|---:|---:|---:|
| **Blind Opus quality (`0–10` / `>= 8`)** | `8.77` (`28/30`) | `7.95` (`21/30`) | **`8.73` (`27/30`)** | **`+0.78` pts** (`6W–24T–0L`) | Parity (`27/30` tied) |
| **Atomic facts (right / wrong / unsup.)** | `234 / 3 / 5` | `220 / 4 / 7` | **`242 / 0 / 2`** | **`+22` right, `0` wrong** | **`+8` right, `0` vs `3` wrong** |
| **Tool calls (failed)** | `108` (`12` · `11.1%`) | `96` (`2` · `2.1%`) | **`94` (`1` · `1.1%`)** | **`0.97x`** (`0.86–1.11`) | **`0.88x`** (`10x` fewer failures) |
| **Model turns** | `121` | **`105`** | `110` | `1.08x` (`0.99–1.19`) | **`0.93x`** (`0.83–1.04`) |
| **Tool latency (median / total)** | `3.82 s` / `117 s` | `3.66 s` / `124 s` | **`2.41 s` / `82 s`** | **`0.61x`** (`27/30` faster) | **`0.64x`** (`24/30` faster) |
| **Wall time (median / total)** | `18.75 s` / `614 s` | `22.00 s` / `686 s` | **`18.65 s` / `588 s`** | **`0.84x`** (`23/30` faster) | **`0.96x`** (`17/30` faster) |
| **First-call cached prefix (`$0.10/M`)** | **`4,259` tok** | `30,514` tok | `21,281` tok (`11,964` on `github` 6) | **`0.70x`** (`-30.3%` schema) | `0` cold sessions across all runs |
| **Reply characters (median / total)** | **`4,425` / `187.6k`** | `11,583` / `463.8k` | `5,555` / `266.3k` | **`0.51x`** (`27/30` smaller) | `1.41x` (`v19` was `2.75x`) |
| **New input tokens (replies / turns)** | **`137.3k`** (`85.7k` / `16.3k`) | `274.7k` (`219.0k` / `12.0k`) | `201.3k` (`127.9k` / **`11.3k`**) | **`0.75x`** (`24/30` lower) | `1.46x` (`-30.6%` turn tokens) |
| **Cached re-read tokens (`$0.10/M`)** | **`742.7k`** (`$0.07`) | `3.51M` (`$0.35`) | `2.64M` (`$0.26`) | **`0.78x`** (`23/30` lower) | `3.79x` (`+$0.19` across 30 q) |
| **Output tokens (`$10.00/M`)** | `56,307` (`$0.56`) | `63,145` (`$0.63`) | **`51,625` (`$0.52`)** | **`0.81x`** (`24/30` lower) | **`0.92x`** (`19/30` lower) |
| **Isolated / Warm-session cost** | **`$1.19` / `$1.19`** | `$2.08` / `$2.08` | `$1.58` / **`$1.48`** | **`0.77x` / `0.71x`** (`25/30`) | `1.35x` / **`1.24x`** (`+$0.009`/q) |

On [multi-tool workflows](questions/workflows/README.md), `v20.3.2` (`github` preset) beat `gh` CLI on GitHub workflows (**`9.25 / 10` vs `9.13 / 10`**, **`0%` vs `23.5%` failed calls**, **`20.4%` faster wall time**), and `v20.3.2` (12 tools) scored a **perfect `10.00 / 10` across all 4 local multi-tool workflows** vs `v19.1.0`'s `9.00 / 10` at **`0.60x` cost** and **`0.38x` reply characters**.

### Local code on disk summary ([all 30 local-core questions](questions/local-core/README.md))

| Metric | `v19.1.0` (`8` tools) | `v20.3.2` (`12` tools) | Paired `v20.3.2` / `v19` (`95%` CI) | `v20.3.2` wins |
|---|---:|---:|---:|---:|
| **Blind Opus quality (`0–10` / `10/10`)** | `9.40` (`25/30` tens · `5` wrong facts) | **`9.97` (`29/30` tens · `0` wrong facts)** | **`+0.57` pts** | **`4W–26T–0L`** (`0` losses) |
| **Tool calls (failed)** | `135` (`48` · **`35.6%`**) | **`74` (`1` · `1.4%`)** | **`0.52x`** (`0.42–0.63`) | **`25 / 30`** (`4` ties) |
| **Tool latency (median / total)** | `1.05 s` / `56 s` | **`0.17 s` / `6 s`** | **`0.14x`** (`0.10–0.22` · **`7.1x` faster**) | **`29 / 30`** |
| **Wall time (median / total)** | `19.10 s` / `598 s` | **`11.70 s` / `353 s`** | **`0.59x`** (`0.52–0.67`) | **`29 / 30`** |
| **Reply characters** | `335,893` | **`121,532`** | **`0.33x`** (`0.26–0.41` · **`3.0x` smaller**) | **`29 / 30`** |
| **New input / Cached / Output** | `234.8k` / `4.30M` / `57.1k` | **`132.5k` / `1.94M` / `33.5k`** | **`0.58x` / `0.45x` / `0.59x`** | **`29–30 / 30`** |
| **Model cost (isolated / warm)** | `$1.94` / `$1.94` | **`$1.06` / `$0.96`** | **`0.55x`** (`0.48–0.62`; **`0.49x` warm**) | **`30 / 30`** |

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
