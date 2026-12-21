# Octocode v20.4.0 — `gh` CLI vs `v19.1.0` vs `v20.4.0`

Single Rust binary (`@octocodeai/octocode-mcp@20.4.0`) compared against direct `gh` CLI and `octocode-mcp@19.1.0` across `30` persistent research turns (`90` answers) and `120` blind reviews.

![Octocode v20.4.0 Benchmark](../assets/benchmark-v20.svg)

## TL;DR

**Upgrading from `v19.1.0` → `v20.4.0`:**

- **Tokens & payload:** `−32.6%` uncached input (`−303.3k` tok), `−16.5%` total context (`1` compaction vs `2`), `−44.4%` tool payload (`1,405.9 → 781.4 kB`).
- **Speed, calls & errors:** `−27.6%` wall time (`54.8m → 39.6m`, P95 `−31.8%`), `−16.9%` tool calls (`160 → 133`), `1.88% → 1.50%` error rate, `6.8×` fewer `>19 KB` spills (`41 → 5`).
- **Footprint:** `−74.5%` startup surface (`18,414 → 4,700` tok), `4×–12×` less live RAM (`140.1 MB → 11–33.5 MB`), `32×–60×` less CPU.
- **Quality & capabilities:** **`9–2` unanimous blind wins (`4.5×`)**, plus new `clasify`, `securityCheck`, inspectable `config` & presets, 8 registries, 13 AST parsers, `tsgo` LSP, code graph, and 19 skills.

**Choosing `v20.4.0` over raw `gh` CLI:**

- **Lower cost & faster turns:** `−19.4%` total context (`−3.66M` tok), `−16.0%` uncached input (`−119.4k` tok), `−14.1%` payload, `−8.0%` wall time (P95 `−13.8%`), fewer model requests (`149 → 143`), lower error rate (`1.68% → 1.50%`).
- **Same top quality, zero shell glue:** `9.87/10` quality, `4.92/5` depth, `28/30` unanimous claim support, **`4–3` unanimous blind wins**.

---

## What's new from `v19` to `v20.4.0`

| Area | `v19.1.0` | `v20.4.0` | Docs |
| --- | --- | --- | --- |
| **Rust engine** | Node.js + TS + partial Rust add-on | Single native Rust binary (`octocode-mcp`) shared by CLI & MCP (`1,298/1,298` E2E checks) | [V20.md](V20.md#one-rust-engine) |
| **`clasify`** *(new)* | — | Semantic scoring & passage extraction (`noul`, `choice`, `score`, `box`) over unread files, search hits, URLs, or images; free `preview: true` + `maxRequests` guard (`OCTOCODE_TYPESAFE_KEY`) | [OCTOCODE_CLASIFY.md](OCTOCODE_CLASIFY.md) |
| **`securityCheck`** *(new)* | — | Advisories across **28 ecosystems** (OSV, GitHub, registries) + `deps.dev` OpenSSF Scorecards (`unscored` ≠ clean); always on CLI, opt-in on MCP (`OCTOCODE_ENABLE_SECURITY=true` / `full`) | [V20.md](V20.md#securitycheck) |
| **Config, presets & install** | Env vars only; fixed `18.4k`-tok catalog | `octocode-mcp config list\|get\|set\|unset\|check\|view`, `.octocoderc`, `install` for **14 MCP clients**, presets (`default` 7t `4,700` tok · `github` 6t `4,058` tok · `local` 4t `3,567` tok · `full` 13t `9,402` / 14t `11,517` tok) | [CONFIGURATION.md](CONFIGURATION.md) |
| **Registries & AST** | `npmSearch` (npm only); combined search | `artifactSearch` (**8 registries**: npm, PyPI, crates, Maven, NuGet, Go, Packagist, RubyGems); `structureSearch` (**13 tree-sitter parsers**); `ghStructure` trees/tags | [OCTOCODE_TOOLS.md](OCTOCODE_TOOLS.md) · [Languages](../packages/octocode-native/docs/engine/SUPPORTED_LANGUAGES_AND_FEATURES.md) |
| **LSP & code graph** | `tsserver` (`29.9G` cold CPU); built-in graph | `lspSearch` with semantic roles, `Class/method` paths, bundled `tsgo`, syntax fallback (`5.5×–20×` less CPU); dedicated [`@octocodeai/octocode-graph`](OCTOCODE_GRAPH.md) (PageRank `map`, confidence-gated `impact`) | [OCTOCODE_CLI.md](OCTOCODE_CLI.md#language-servers) · [OCTOCODE_GRAPH.md](OCTOCODE_GRAPH.md) |
| **GitHub history & wire** | YAML; repeated `owner`/`repo`/`goal` per row | `workflowRun`, Dependabot & code-scanning alerts, full `diff`, `next.log`; hoisted scope, grouped `ranges`, `view:"auto"`, top-level `next` cursors (`0%` dupes), runnable `correctInput` repairs | [TOOL_DATA_CONTRACT.md](TOOL_DATA_CONTRACT.md) |
| **Safety & skills** | Basic filtering; 8 skills | Workspace-bounded reads, `.env`/key files always withheld, value-only `[REDACTED-…]` masking; **19 bundled Agent Skills** | [SECURITY.md](SECURITY.md) · [skills](../skills/README.md) |

---

## Why `v20` wins in practice

Same step — resolve `espree` to its commit and read two spans of `lib/espree.js`:

```bash
# gh CLI — multi-step shell plumbing, whole-file download
npm view espree repository version
gh api repos/eslint/js/contents/packages/espree/lib/espree.js?ref=<sha> \
  --jq '.content' | base64 -d | nl -ba | sed -n '185,350p;390,730p'
```

```json
// v20.4.0 MCP — 1 call, hoisted scope, grouped ranges, AST-minified 5+ line logic (view:"content" for comment quotes)
{
  "owner": "eslint",
  "repo": "js",
  "ref": "<sha>",
  "queries": [
    { "path": "packages/espree/lib/espree.js", "ranges": [{ "startLine": 185, "endLine": 350 }, { "startLine": 390, "endLine": 730 }], "view": "auto" },
    { "path": "packages/espree/package.json", "view": "content" }
  ]
}
```

(`v19.1.0` repeated `owner`, `repo`, `branch`, `goal`, and `reasoning` on every row in YAML, hitting `1.41 MB` and `41` host `>19 KB` spills.)

![30-Turn Persistent Context & Token Trajectory](../assets/benchmark-v20-trajectory.svg)

---

## Full measurements

### 1. Context, tokens, payload & blind quality (`30` turns, `120` blind reviews)

| Metric | `gh` CLI | `v19.1.0` MCP | `v20.4.0` MCP | `v20` vs `v19.1.0` | `v20` vs `gh` CLI |
| --- | ---: | ---: | ---: | ---: | ---: |
| Total context sent (`input`) | 18,909,969 | 18,248,065 | **15,245,627** | **−16.5% (−3.00M)** | **−19.4% (−3.66M)** |
| Cached input (`hit %`) | 18.16M (96.1%) | 17.32M (94.9%) | **14.62M (95.9%)** | +1.0 pt hit | −0.2 pt hit |
| Avg context / request (`compacts`) | 126,913 (`1 @ Q26`) | 120,053 (`2 @ Q20,28`) | **106,613 (`1 @ Q26`)** | **−11.2% (−1)** | **−16.0% (0)** |
| Uncached input (`input - cached`) | 747,373 | 931,181 | **627,930** | **−32.6% (−303.3k)** | **−16.0% (−119.4k)** |
| Follow-up / first-request fresh | 593.0k / 154.4k | 763.4k / 167.7k | **491.4k / 136.6k** | **−35.6% / −18.6%** | **−17.1% / −11.5%** |
| Model output tokens | 58,564 | 72,425 | 76,190 | +5.2% | +30.1% |
| In-context tool payload | 910.1 kB | 1,405.9 kB | **781.4 kB** | **−44.4% (−624.5 kB)** | **−14.1% (−128.8 kB)** |
| Blind quality / depth (`gh` panel, 60v) | 9.88 / 4.92 | — | **9.87 / 4.92** | — | Parity (−0.02 / 0.00) |
| Support / unanimous wins (`gh` panel) | 28/30 · 3 (`Q5,9,30`) | — | **28/30 · 4 (`Q2,16,25,27`)** | — | **4–3 (14 ties, 9 splits)** |
| Blind quality / depth (`v19` panel, 60v) | — | 9.83 / 4.73 | **9.87 / 4.83** | **+0.04 / +0.11** | — |
| Support / unanimous wins (`v19` panel) | — | 26/30 · 2 (`Q28,30`) | **27/30 · 9 (`Q2,6,11,15,16,19,25,27,29`)** | **9–2 (4.5× · 13t, 6s)** | — |

### 2. Speed, tool calls & failures / errors

| Metric | `gh` CLI | `v19.1.0` MCP | `v20.4.0` MCP | `v20` vs `v19.1.0` | `v20` vs `gh` CLI |
| --- | ---: | ---: | ---: | ---: | ---: |
| 30-turn wall (`session + startup`) | 2,587.1s (2,588.1s) | 3,285.3s (3,286.3s) | **2,378.9s (2,379.9s)** | **−27.6% (−906s)** | **−8.0% (−208s)** |
| Mean / median / P95 turn time | 86.2s / 66.2s / 240.0s | 109.5s / 80.4s / 303.4s | **79.3s / 64.9s / 206.8s** | **−27.6% / −19.2% / −31.8%** | **−8.0% / −2.0% / −13.8%** |
| Fastest / slowest turn (`min` / `max`) | 26.7s / 333.4s | 31.8s / 386.2s | **22.9s / 278.0s** | **−28.1% / −28.0%** | **−14.3% / −16.6%** |
| Model requests (round-trips) | 149 (4.97/Q) | 152 (5.07/Q) | **143 (4.77/Q)** | **−5.9% (−9)** | **−4.0% (−6)** |
| Tool calls (`sub-queries / cmds`) | 119 (255) | 160 (343) | **133 (273)** | **−16.9% (−20.4% sub)** | +11.8% (+7.1% sub) |
| Failed / incomplete turns | **0 / 30** | **0 / 30** | **0 / 30** | 0 | 0 |
| Genuine tool errors (`error rate`) | 2 / 119 (1.68%) | 3 / 160 (1.88%) | **2 / 133 (1.50%)** | **−1 (−0.38 pt)** | **0 (−0.18 pt)** |
| `>19 KB` host context-spill trims | 0 / 119 (0.0%) | 41 / 160 (25.6%) | **5 / 133 (3.8%)** | **6.8× fewer (−36)** | +5 |
| All-16-tool E2E checks (`61` cases) | n/a | n/a | **1,298 / 1,298 (0 fail)** | Offline + live | CLI + stdio MCP |

- **Call mix & errors:** `gh` (`100` `gh`, `15` `shell`, `4` `gh+npm`; exit `1` on `Q5`, `Q26`) · `v19` (`90` `ghGetFileContent`, `29` `ghSearch`, `24` `ghSearchHistory`, `14` `ghGetHistoryItem`, `3` `npmSearch`; failed `ghGetFileContent` on `Q1, Q5, Q29`) · `v20` (`76` `ghGetFileContent` / `187` queries, `18` `ghGetHistoryItem`, `17` `ghStructure`, `15` `ghSearchCode`, `3` `artifactSearch`, `2` `ghSearchRepo`, `2` `ghSearchHistory`; `invalidInput` on `Q4, Q8`, `0` retries).

### 3. Startup surface, live `RSS` & per-call CPU (`v19.1.0` → `v20.4.0`)

| Measurement (`v20` · *`v19`*) | `v19.1.0` (Node.js) | `v20.4.0` (Rust) | Gain |
| --- | ---: | ---: | --- |
| Default startup (`7`t GitHub + `artifactSearch`) | 18,414 tok (`84.4 kB`, 9t) | **4,700 tok (`18.9 kB`, 7t)** | **3.92× smaller (−74.5%)** |
| `full` preset (`13`t / `14`t w/ `clasify`) | 18,414 tok (`84.4 kB`, 9t) | **9,402 tok (`38.1 kB`) · 11,517 tok** | **1.96× smaller (−48.9% @ 13t)** |
| Live 30-turn persistent session `RSS` | 140.1 MB | **11.0–33.5 MB** | **4.2×–12.7× less RAM** |
| `ghGetFileContent` 1–120 · *`ghGetFileContent`* | 98 MB · 2,088M instr | **27 MB · 40M instr** | **3.6× RAM · 52× CPU** |
| `ghStructure` tree · *`ghSearch` tree* | 97 MB · 2,096M instr | **27 MB · 35M instr** | **3.6× RAM · 60× CPU · 3.4× smaller** |
| `ghGetHistoryItem` PR · *`ghGetHistoryItem` PR* | 99 MB · 2,074M instr | **28 MB · 59M instr** | **3.5× RAM · 35× CPU · 6.1× smaller** |
| `artifactSearch` resolve · *`npmSearch`* | 99 MB · 2,085M instr | **27 MB · 55M instr** | **3.7× RAM · 38× CPU · 3.5× smaller** |
| `localFetch` 1–120 · *`localGetFileContent`* | 79 MB · 369M instr | **24 MB · 7.9M instr** | **3.3× RAM · 47× CPU** |

Cold-call caveats ([full table](V20.md#cost-per-tool-call)): whole-tree `localSearch` (`+7%` cold CPU, `143` vs `97 MB`, `16×` cheaper on repeat), cold `lspSearch` `documentSymbols` (`+17%` starting `tsgo`, `2.4×` cheaper on repeat), and cold `ghSearchCode`/`ghSearchRepo` network wall (`+0.5–1.0s`).

### 4. Optimization curve & standout turns

| Iteration (`uncached input vs paired gh CLI`) | Scope | Delta | Ledger |
| --- | --- | ---: | --- |
| Original v20 baseline | 40 pairs (20Q × 2 models) | +48.1% | [`previous.csv`](../packages/octocode-benchmark/results/first-run/previous.csv) |
| `octocode-mcp@19.1.0` (`v19`) | 30 persistent turns (`Carbon:low`) | +24.6% | [`octo-carbon-3way-summary.csv`](../packages/octocode-benchmark/results/tool-efficiency/octo-carbon-3way-summary.csv) |
| Short startup → targeted discovery → shared scope | 40–60 pairs | +13.4% → +9.3% → +3.6% | [`first-run`](../packages/octocode-benchmark/results/first-run/README.md) · [`results`](../packages/octocode-benchmark/results/README.md) · [`selection.md`](../packages/octocode-benchmark/results/tool-efficiency/selection.md) |
| **`v20.4.0` (`view:"auto"` + tree absence)** | **30 persistent turns (`Carbon:low`)** | **−16.0%** | [`isolation-tools.md`](../packages/octocode-benchmark/results/tool-efficiency/isolation-tools.md#paired-30-question-carbon-check) |

- **Unanimous `v20` wins over both `gh` & `v19`:** `Q2` (`@sindresorhus/is` tree-bounded absence: `55.4s`, `10/10`, `−55.6%` bytes vs `v19`), `Q16` (`eslint → espree → acorn`: `37.7s` vs `167.0s` `gh` / `102.4s` `v19`, `+1.0` depth), `Q25`, `Q27`.
- **Largest token drops:** `Q6` (`94.6k → 22.1k` vs `gh`), `Q17` (`79.1k → 10.8k`, `−270.6s` vs `gh`), `Q20` (`97.1k → 10.2k` vs `v19`), `Q21` (`71.5k → 32.8k` vs `v19`, preserving `// Overload 1..13` in `content` while minifying `ReactAgent.ts` in `auto`), `Q26` (`102.4k → 27.1k` vs `gh`), `Q29` (`62.3k → 26.2k` vs `v19`).
- **Challenger wins:** `gh` CLI on `Q5`, `Q9`, `Q30`; `v19.1.0` on `Q28`, `Q30` (secondary citation details; `v20` still saved `10–179 kB` on `Q5, Q28, Q30`).

---

## Models used, setup & benchmark references

### Models & execution modes

| Role | Model | Harness & mode |
| --- | --- | --- |
| **Researcher (all 3 arms)** | `gemini-custom/gemini-4-carbon:low` | `octocode --mode rpc`, `--no-session`, `exposure: "direct"`, `low` thinking verified via `get_state`, 30 persistent turns/arm |
| **Blind Judge 1** | `gemini-custom/gemini-4-carbon:low` | `--no-tools`, isolated temp dir, withheld answer key, coin-flipped anonymous `X`/`Y` (`60` verdicts: `30` `gh`-vs-`v20` + `30` `v19`-vs-`v20`) |
| **Blind Judge 2** | `gemini-custom/gemini-4-neon:low` | Same isolated `--no-tools` blind setup (`60` verdicts; `120` total) |
| **Historical progression runs** | Astra & Sol (Codex / Antigravity) | Earlier 20Q & 30Q paired runs (`+48.1% → +3.6%`, linked below) |

- **Arms:** `gh` (`--tools bash`, `OCTOCODE_MCP=0`) · `v19.1.0` (`--no-builtin-tools`, `octocode-mcp@19.1.0`, 9 default tools) · `v20.4.0` (`--no-builtin-tools`, SHA-256-pinned `20.4.0+126c0ec5` `48afb3e67bf5...`, 7 default tools, `output.minifyDefault: false`, private Unix worker socket drained on exit).

### Benchmark docs & raw data

| Resource | Link |
| --- | --- |
| **Benchmark suite & `G01`–`G20` bank** | [`packages/octocode-benchmark/README.md`](../packages/octocode-benchmark/README.md) · [`answers.md`](../packages/octocode-benchmark/answers.md) |
| **Methodology, harness & release checks** | [`HARNESS.md`](../packages/octocode-benchmark/HARNESS.md) · [`SKILL.md`](../packages/octocode-benchmark/SKILL.md) · [`CHECKS.md`](../packages/octocode-benchmark/CHECKS.md) · [`instructions/session.md`](../packages/octocode-benchmark/instructions/session.md) · [`instructions/judge.md`](../packages/octocode-benchmark/instructions/judge.md) |
| **Runner, isolation & telemetry scripts** | [`agent.mjs`](../packages/octocode-benchmark/scripts/agent.mjs) · [`octocode.mjs`](../packages/octocode-benchmark/scripts/octocode.mjs) · [`workers.mjs`](../packages/octocode-benchmark/scripts/workers.mjs) · [`metrics.mjs`](../packages/octocode-benchmark/scripts/metrics.mjs) · [`overlap.mjs`](../packages/octocode-benchmark/scripts/overlap.mjs) · [`e2e.mjs`](../skills-dev/octocode-dev/scripts/e2e.mjs) |
| **3-way CSV ledgers** | [`octo-carbon-3way-summary.csv`](../packages/octocode-benchmark/results/tool-efficiency/octo-carbon-3way-summary.csv) · [`octo-carbon-3way-questions.csv`](../packages/octocode-benchmark/results/tool-efficiency/octo-carbon-3way-questions.csv) · [`octo-carbon-v19-reviews.csv`](../packages/octocode-benchmark/results/tool-efficiency/octo-carbon-v19-reviews.csv) |
| **Paired `gh`-vs-`v20` CSV ledgers** | [`octo-carbon-summary.csv`](../packages/octocode-benchmark/results/tool-efficiency/octo-carbon-summary.csv) · [`octo-carbon-pairs.csv`](../packages/octocode-benchmark/results/tool-efficiency/octo-carbon-pairs.csv) · [`octo-carbon-actions.csv`](../packages/octocode-benchmark/results/tool-efficiency/octo-carbon-actions.csv) · [`octo-carbon-reviews.csv`](../packages/octocode-benchmark/results/tool-efficiency/octo-carbon-reviews.csv) |
| **Isolation, microbenchmarks & E2E** | [`isolation-tools.md`](../packages/octocode-benchmark/results/tool-efficiency/isolation-tools.md) · [`isolation-e2e.csv`](../packages/octocode-benchmark/results/tool-efficiency/isolation-e2e.csv) · [`tool-efficiency/README.md`](../packages/octocode-benchmark/results/tool-efficiency/README.md) · [`V20.md`](V20.md) |
| **Historical Astra & Sol studies** | [`results/README.md`](../packages/octocode-benchmark/results/README.md) · [`final-research.md`](../packages/octocode-benchmark/results/tool-efficiency/final-research.md) · [`selection.md`](../packages/octocode-benchmark/results/tool-efficiency/selection.md) |
