# Benchmark comparison: Local `@octocodeai/octocode-mcp` `20.4.0+8cb37349` vs `octocode-mcp@19.1.0` vs `gh` CLI

Empirical head-to-head evaluation of the freshly built local release binary **`octocode-mcp 20.4.0+8cb37349`** (`profile: release`, native SHA-256 `e88722bbbc7e70fafd0348b2eac9b665473a9b8ce15d1e66b16a19c57d9b203a`) against the reused **`octocode-mcp@19.1.0`** and read-only **`gh` CLI `2.96.0`** baselines. All local `v20.4.0` trials ran **strictly one-by-one (`jobs: 1`, `warmup: true`)** in an isolated workspace outside this repository (`~/octocode-bench-20261210/`) with `0` preloaded skills, `0` cold sessions, `0` rate-limited calls, and `0` timeouts across all **102** new `v20.4.0` sessions, then underwent fresh blind `claude-opus-5-5` judging (`first` + reverse-order `swap`) alongside the reused `v19.1.0` and `gh` CLI transcripts.

[Release scorecard & 426-check E2E receipt (`SCORECARD.md`)](SCORECARD.md) · [GitHub per-question ledger](../../baselines/github30.md) · [Local per-question ledger](../../baselines/local-core30.md) · [GitHub question set](../../../questions/github/README.md) · [Local disk question set](../../../questions/local-core/README.md) · [Multi-tool workflows](../../../questions/workflows/README.md) · [Tool & security checks (`CHECKS.md`)](../../../CHECKS.md) · [Round manifests](../../../harness/rounds/)

## TL;DR

| Pillar | Local `v20.4.0` (`20.4.0+8cb37349`) | `v19.1.0` / `gh` CLI | Takeaway |
|---|---|---|---|
| **Quality** | **`9.76/10`** (68q) · **`10.00/10`** (30 local) · **`9.85/10`** (30 GH) · **`0` wrong facts** (`310` right) | `v19` `8.55` (`11` wrong) · `gh` `8.58` (`3` wrong) | **`12W–0L`** vs `gh`, **`19W–0L`** vs `v19` on GH; **`30/30`** tens on local |
| **Tokens** | Local: **`291.9k`** excl. cache / **`2.50M`** cached (`$1.77`) · Schema: **`21.3k`** (`12.0k` `gh` 6) · **`$0.146`**/all-right | `v19` local: `291.9k` / `4.30M` (`$1.94`) · Schema `30.5k` · `$0.178`/all-right | **`-41.7%`** local cache reads, **`-30.2%`** schema; GH cross-host (`2.1.341` vs `2.1.339`)\* |
| **Time** | Local: **`0.30 s`** med tool / **`554 s`** wall · GH: `3.99 s` med tool / `1,210 s` wall\* | `v19` local: `1.05 s` med / `598 s` wall · `gh`: `3.82 s` / `614 s` | **`3.5x`** faster median local tool time, faster local wall time |
| **Reliability** | **`0.0%`** local fail (`0/95`) · **`0.5%`** `gh`-preset fail (`1/204`) · **`426/426`** E2E · `27/27` skills | `v19` local: `35.6%` (`48/135`) · `gh`: `12.8%` (`16/125`) | **`25x`** fewer GH failures than `gh` CLI; `0.00%` walk repeats |

*\*Host note: local `v20.4.0` ran on Claude Code `2.1.341`; reused `v19.1.0` & `gh` ran on `2.1.339` (`mixedHosts: true` — cross-host cost/time/token ratios are not directly comparable).*

```text
Octocode v20.4.0 (local release, CC 2.1.341) vs v19.1.0 & gh CLI (CC 2.1.339)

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

---

## 1. Executive summary across all suites

### A. 3-way GitHub research (30 canonical questions, simultaneous 3-way blind grading)

| Pillar · Metric | `gh` CLI (`2.96.0`, CC `2.1.339`) | `v19.1.0` (`8` tools, CC `2.1.339`) | `v20.4.0` (`12` tools, CC `2.1.341`) | `v20.4.0` (`github` `6` tools, CC `2.1.341`)\* |
|---|---:|---:|---:|---:|
| **Quality · Blind Opus score (0–10 mean)** | `8.58` (`6/30` tens · `24/30 >= 8`) | `7.68` (`5/30` tens · `18/30 >= 8`) | **`9.85` (`25/30` tens · `30/30 >= 8`)** | **`9.88` (`26/30` tens · `30/30 >= 8`)** |
| **Quality · Swap-confirmed W–T–L** | `0W–16T–12L` vs `v20` | `0W–10T–19L` vs `v20` | **`12W–16T–0L` vs `gh` · `19W–10T–0L` vs `v19`** | **`12W–18T–0L` vs `gh`** |
| **Quality · Atomic facts (right / wrong / unsup.)** | `237 / 3 / 3` (`10/30` all-right) | `220 / 5 / 6` (`5/30` all-right) | **`267 / 0 / 0` (`20/30` all-right)** | **`268 / 0 / 1` (`20/30` all-right)** |
| **Reliability · Tool calls (failed)** | `108` (`12` · `11.1%`) | `96` (`2` · `2.1%`) | `208` (`5` · `2.4%`) | **`182` (`1` · `0.5%`)** |
| **Reliability · Rate limits / Timeouts / Empty** | `0 / 0 / 0` | `0 / 0 / 0` | **`0 / 0 / 0`** | **`0 / 0 / 0`** |
| **Speed · Model turns** | `121` | `105` | `170` | `153` |
| **Speed · Tool latency (median / total)** | `3.82 s` / `117 s` | `3.66 s` / `124 s` | `3.99 s` / `290 s` | `4.50 s` / `183 s` |
| **Speed · Wall time (median / total)** | `18.75 s` / `614 s` | `22.00 s` / `686 s` | `29.75 s` / `1,210 s` | `31.15 s` / `1,044 s` |
| **Cached MCP · First-call cached prefix** | `4,259` tok (`0` cold) | `30,514` tok (`0` cold) | **`21,300` tok (`-30.2%` vs `v19`)** | **`12,001` tok (`0` cold)** |
| **Payload · Reply characters (median / total)** | `4,425` / `187,561` | `11,583` / `463,801` | `20,413` / `959,931` | `24,699` / `951,326` |
| **Payload · Repeated source lines (walk pages)** | not numbered | not numbered | `4.20%` (**`0.00%` walk**) | `2.99%` (**`0.00%` walk**) |
| **Tokens · Total minus cache (`new + output`)** | `193,637` | `337,850` | `697,508` | `670,837` |
| **Tokens · New input / Output / Cached re-reads** | `137.3k` / `56.3k` / `742.7k` | `274.7k` / `63.1k` / `3.51M` | `565.3k` / `132.2k` / `5.24M` | `547.1k` / `123.7k` / `3.20M` |
| **Cost · Total / Per all-right answer** | `$1.19` / `$0.119` | `$2.08` / `$0.416` | `$4.11` / **`$0.205`** (`0.49x` `v19`) | `$3.75` / **`$0.187`** |

*\*2-way blind judged against `gh` CLI in `20.4.0-2026-12-10-gh.json`.*

### B. Local code on disk (30 questions) & Multi-tool workflows (8 workflows)

| Scope · Metric | `v19.1.0` (`8` tools, CC `2.1.339`) | `v20.4.0` (`12` tools, CC `2.1.341`) | Notes |
|---|---:|---:|---|
| **Local disk (30 questions)** | | | |
| Blind Opus quality (`0–10` / tens / W–T–L) | `9.32` (`23/30` tens) | **`10.00` (`30/30` tens · `4W–26T–0L`)** | **Perfect `30/30` `10/10`, `0` losses** |
| Atomic facts (`13` rubric-keyed questions) | `37` right · `5` wrong (`10/13` all-right) | **`42` right · `0` wrong (`12/13` all-right)** | **`$0.060` vs `$0.077` per all-right** |
| Tool calls (failed) | `135` (`48` · `35.6%`) | **`95` (`0` · `0.0%`)** | **Zero failed calls across all 30 questions** |
| Model turns | `127` | **`103`** | **`0.80x` (`16/30` fewer)** |
| Tool latency (median / total) | `1.05 s` / `56 s` | **`0.30 s`** / `72 s` | **`3.5x` faster median tool latency** |
| Wall time (median / total) | `19.10 s` / `598 s` | **`14.45 s` / `554 s`** | **Faster median and total wall time** |
| Reply characters (median / total) | `10,127` / `335,893` | **`7,720` / `310,502`** | **`0.00%` walk-page repeats** |
| Total tokens minus cache (`new + output`) | `291,885` (`234.8k` + `57.1k`) | **`291,918`** (`233.6k` + `58.3k`) | Parity on non-cached tokens; **`-41.7%` cached re-reads** |
| Cached re-reads / Total cost | `4.30M` / `$1.94` | **`2.50M` / `$1.77`** | **`0.88x` cost (`17/30` cheaper) despite CC `2.1.341`** |
| **GitHub workflows (4 workflows, W2–W5)** | | | |
| Blind Opus quality / Failed calls / Cost | `8.75` / `0/18` / `$0.44` | **`10.00` (`4/4` tens) / `0/18` / `$0.35`** | `v20` (`github` 6): **`10.00`**, `0/22` failed, `$0.31` vs `gh` `9.75` (`4/17` failed) |
| **Local workflows (4 workflows, W7–W10)** | | | |
| Blind Opus quality / Failed calls / Cost | `8.88` / `8/29` (`27.6%`) / `$0.58` | `7.50` (`3/4` tens) / **`0/35` (`0.0%`)** / `$0.61` | `W7`/`W8`/`W9` all **`10/10`** (`2W–1T`); `W10` hit Claude Code `noAnswer` (`0/10`) |
| **All 68 questions (`v20.4.0` vs `v19.1.0`)** | | | |
| Blind Opus quality (`0–10` / tens / W–T–L) | `8.55` (`29/68` tens · `51/68 >= 8`) | **`9.76` (`60/68` tens · `67/68 >= 8` · `23W–44T–1L`)** | **`+1.21` pts** |
| Atomic facts (`43` rubric-keyed questions) | `256` right · `11` wrong · `7` unsup. (`16/43`) | **`310` right · `0` wrong · `0` unsup. (`33/43`)** | **`2.1x` more all-right answers; `$0.146` vs `$0.178`/all-right** |
| Tool calls (failed) | `278` (`58` · `20.9%`) | `356` (**`5` · `1.4%`**) | **`15x` lower failure rate** |
| Total tokens minus cache (`new + output`) | `804,700` (`659.5k` + `145.2k`) | `1,154,427` (`933.5k` + `221.0k`) | Cached re-reads: **`8.94M`** (`v20`) vs `9.49M` (`v19`) |

### C. Total tokens minus cache (`new input + output`) across all suites

| Suite | Arm | Host | Total tokens minus cache (`new + output`) | New input (`$2–4/M`) | Output (`$10/M`) | Cached re-reads (`$0.10/M`) | Total incl. cache |
|---|---|---|---:|---:|---:|---:|---:|
| **GitHub (30q)** | `gh` CLI | `2.1.339` | **`193,637`** | `137,330` | `56,307` | `742,720` | `936,357` |
| **GitHub (30q)** | `v19.1.0` (8) | `2.1.339` | `337,850` | `274,705` | `63,145` | `3,508,833` | `3,846,683` |
| **GitHub (30q)** | `v20.4.0` (`github` 6) | `2.1.341` | `670,837` | `547,132` | `123,705` | `3,204,161` | `3,874,998` |
| **GitHub (30q)** | `v20.4.0` (12) | `2.1.341` | `697,508` | `565,276` | `132,232` | `5,238,541` | `5,936,049` |
| **GitHub workflows (4q)** | `gh` CLI | `2.1.339` | **`23,017`** | `16,682` | `6,335` | `96,679` | `119,696` |
| **GitHub workflows (4q)** | `v20.4.0` (`github` 6) | `2.1.341` | `53,194` | `41,525` | `11,669` | `308,472` | `361,666` |
| **GitHub workflows (4q)** | `v20.4.0` (12) | `2.1.341` | `57,813` | `44,884` | `12,929` | `409,813` | `467,626` |
| **GitHub workflows (4q)** | `v19.1.0` (8) | `2.1.339` | `75,684` | `66,071` | `9,613` | `751,111` | `826,795` |
| **All GitHub + WF (34q)** | `gh` CLI | `2.1.339` | **`216,654`** | `154,012` | `62,642` | `839,399` | `1,056,053` |
| **All GitHub + WF (34q)** | `v19.1.0` (8) | `2.1.339` | `413,534` | `340,776` | `72,758` | `4,259,944` | `4,673,478` |
| **All GitHub + WF (34q)** | `v20.4.0` (`github` 6) | `2.1.341` | `724,031` | `588,657` | `135,374` | `3,512,633` | `4,236,664` |
| **All GitHub + WF (34q)** | `v20.4.0` (12) | `2.1.341` | `755,321` | `610,160` | `145,161` | `5,648,354` | `6,403,675` |
| **Local disk (30q)** | `v19.1.0` (8) | `2.1.339` | `291,885` | `234,780` | `57,105` | `4,299,859` | `4,591,744` |
| **Local disk (30q)** | `v20.4.0` (12) | `2.1.341` | **`291,918`** | `233,637` | `58,281` | **`2,504,822`** | **`2,796,740`** |
| **Local workflows (4q)** | `v19.1.0` (8) | `2.1.339` | `99,281` | `83,901` | `15,380` | `933,616` | `1,032,897` |
| **Local workflows (4q)** | `v20.4.0` (12) | `2.1.341` | `107,188` | `89,670` | `17,518` | **`786,681`** | **`893,869`** |
| **All 68 questions** | `v19.1.0` (8) | `2.1.339` | `804,700` | `659,457` | `145,243` | `9,493,419` | `10,298,119` |
| **All 68 questions** | `v20.4.0` (12) | `2.1.341` | `1,154,427` | `933,467` | `220,960` | **`8,939,857`** | **`10,094,284`** |

---

## 2. Per-question ledgers

- **30 GitHub questions (3-way + `github` preset):** [baselines/github30.md](../../baselines/github30.md)
- **30 Local disk questions (`v20.4.0` vs `v19.1.0`):** [baselines/local-core30.md](../../baselines/local-core30.md)

### Multi-tool workflows (8 workflows)

| Workflow | `v20.4.0` (12) score | `v20.4.0` (12) calls (fail) | `v20.4.0` (12) cost | `v19.1.0` (8) score | `v19.1.0` (8) calls (fail) | `v19.1.0` (8) cost | `gh` CLI score / calls (fail) | `v20` (`github` 6) score / cost |
|---|---:|---:|---:|---:|---:|---:|---:|---:|
| [W2](../../../questions/workflows/W2.md) | **`10`** | `4 (0)` | `$0.1569` | `10` | `5 (0)` | `$0.1790` | `9` / `4 (1)` | **`10`** / `$0.1146` |
| [W3](../../../questions/workflows/W3.md) | **`10`** | `6 (0)` | `$0.0832` | `7` | `4 (0)` | `$0.0642` | `10` / `6 (1)` | **`10`** / `$0.0809` |
| [W4](../../../questions/workflows/W4.md) | **`10`** | `4 (0)` | `$0.0361` | `10` | `5 (0)` | `$0.1190` | `9` / `4 (1)` | **`10`** / `$0.0372` |
| [W5](../../../questions/workflows/W5.md) | **`10`** | `4 (0)` | `$0.0736` | `8` | `4 (0)` | `$0.0809` | `10` / `3 (1)` | **`10`** / `$0.0808` |
| [W7](../../../questions/workflows/W7.md) | **`10`** | `9 (0)` | `$0.1749` | `8` | `6 (2)` | `$0.1194` | — | — |
| [W8](../../../questions/workflows/W8.md) | **`10`** | `5 (0)` | `$0.0630` | `10` | `5 (2)` | `$0.0676` | — | — |
| [W9](../../../questions/workflows/W9.md) | **`10`** | `9 (0)` | `$0.1604` | `8` | `9 (2)` | `$0.2229` | — | — |
| [W10](../../../questions/workflows/W10.md) | `0`\* | `12 (0)` | `$0.2141` | `9.5` | `9 (2)` | `$0.1727` | — | — |

*\*`wf-W10` completed all 12 tool calls with `0` errors (`1.01 s` total tool latency), then hit Claude Code `2.1.341`'s `end_turn` `noAnswer` quirk (`126`-byte final message).*

---

## 3. How we executed & reproducibility

- **Methodology & environment:** Follows [METHOD.md](../../../METHOD.md) (blind `first` + reverse-order `swap` judging, atomic fact rubrics, prompt-cache accounting), [TESTING_ENV.md](../../../TESTING_ENV.md) (strict isolation outside the repo, clean `HOME`/`TMPDIR`, `--disable-slash-commands`, strict tool allowlists), and [local/README.md](../../../local/README.md) (15 pinned local repository clones).
- **Build & verification:** Built locally with `dev build` (`profile: release`), frozen via `dev pin` (`20.4.0+8cb37349`, SHA-256 `e88722bbbc7e…b203a`), and verified with `dev e2e --tier all --bin <pin>` (`36/36` cases, `426/426` checks, [CHECKS.md](../../../CHECKS.md)) and `dev skills:check` (`27/27` skills `OK`).
- **Harness & manifests:** Executed with the [benchmark harness](../../../harness/README.md) (`jobs: 1`, `warmup: true`, `--arms v20`, reusing previously recorded `v19.1.0` and `gh` CLI runs): [`20.4.0-2026-12-10-v19.json`](../../../harness/rounds/20.4.0-2026-12-10-v19.json), [`20.4.0-2026-12-10-gh.json`](../../../harness/rounds/20.4.0-2026-12-10-gh.json), and [`20.4.0-2026-12-10-three-way.json`](../../../harness/rounds/20.4.0-2026-12-10-three-way.json).
- **Billing & transcripts:** Exact provider token pricing (`$2/M` input, `$4/M` 1-hour cache write, `$0.10/M` cache read, `$10/M` output; `0.00%` worst relative session error). Raw transcripts are preserved outside the repository under `~/octocode-bench-20261210/`.
