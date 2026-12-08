# Benchmark comparison: `@octocodeai/octocode-mcp@20.3.2` vs `octocode-mcp@19.1.0` vs `gh` CLI

Empirical head-to-head evaluation of published **`@octocodeai/octocode-mcp@20.3.2`** (`20.3.2+705cdbab`, release binary SHA-256 `21da1898a94feefb492fab86dfa8599133f161a0b73377fca06faea4e7b049a6`) against published **`octocode-mcp@19.1.0`** and read-only **`gh` CLI `2.96.0`** on **Claude Code `2.1.339`** (`claude-sonnet-5-5` runners, blind `claude-opus-5-5` judges with reverse-order swap confirmation). Every trial ran **strictly one-by-one (`jobs: 1`)** in an isolated workspace outside this repository with `0` preloaded skills, `0` repository leaks, and warm prompt-cached MCP tool schemas (`0` cold sessions, `0` rate-limited calls, `0` timeouts, `0` missing answers across all **306** graded runs).

[Release scorecard & 426-check E2E receipt (`SCORECARD.md`)](SCORECARD.md) · [GitHub question set](../../../questions/github/README.md) · [Local disk question set](../../../questions/local-core/README.md) · [Multi-tool workflows](../../../questions/workflows/README.md) · [Tool & security checks (`CHECKS.md`)](../../../CHECKS.md) · [Round manifests](../../../harness/rounds/)

> **Summary — Overall Winner: `@octocodeai/octocode-mcp@20.3.2`**
> - **Answer quality & factual precision — Zero wrong facts across all 68 questions:** Across the full 68-question benchmark (30 GitHub + 30 Local + 8 multi-tool workflows), `v20.3.2` (`12` tools) beat `v19.1.0` **`9.43 / 10` vs `8.77 / 10`** (**`13` swap-confirmed wins, `55` ties, `0` losses**; `67 / 68` answers scored `>= 8`), citing **`284` right atomic facts and `0` wrong facts** vs `v19.1.0`'s `265` right and `10` wrong. In simultaneous 3-way blind grading on 30 GitHub questions, `v20.3.2` delivered the **most verified facts (`242` right, `0` wrong, `2` unsupported)** ahead of both `gh` CLI (`234` right, `3` wrong, `5` unsupported) and `v19.1.0` (`220` right, `4` wrong, `7` unsupported), tying `gh` CLI on overall score (`8.73` vs `8.77`, `27 / 30` tied) while beating `v19.1.0` (`7.95`) by **`+0.78` points** (`6W–24T–0L`).
> - **Speed & reliability — Fastest and `10x` safer on GitHub:** Fastest total wall time (**`588 s`** vs `gh` `614 s` and `v19` `686 s`), fastest tool execution (**`82 s`** total / **`2.41 s`** median vs `gh` `117 s` / `3.82 s` and `v19` `124 s` / `3.66 s` — **`0.64x` `gh`** on `24/30` questions and **`0.61x` `v19`** on `27/30`), and **`10x` lower call failure rate than `gh` CLI** (**`1.1%`** [`1/94`] vs `gh` `11.1%` [`12/108`] and `v19` `2.1%` [`2/96`]).
> - **Cached MCP schema & token economics — Pennies of overhead (`+$0.009`/question over `gh` CLI):** Once MCP `tools/list` schemas and `initialize.instructions` sit in prompt cache (`$0.10/M` cache reads), `v20.3.2`'s `12`-tool cached prefix (`21,281` tokens — **`30.3%` smaller than `v19`'s `30,514` tokens** despite adding 4 tools) plus multi-turn re-reads add only **`+$0.19` across all 30 GitHub questions** (`$0.006`/question). `v20.3.2` produces the **fewest output tokens (`51,625`, `0.92x` `gh`, `0.81x` `v19`)** and **fewest agent-turn tokens (`11,291`, `-30.6%` vs `gh`)** of all three agents.
> - **Local code on disk & workflows — Clean sweep over `v19.1.0` (`gh` CLI cannot run):** On all **30 local-disk questions**, `v20.3.2` scored **`9.97 / 10`** (`29 / 30` perfect `10/10`, `30 / 30` `>= 9`; vs `v19` `9.40 / 10`), ran tools **`7.1x` faster** (`0.14x` geometric mean, `6 s` vs `56 s` total, `29/30` faster), returned **`3.0x` smaller replies** (`0.33x`, `121.5k` vs `335.9k` chars, `29/30` smaller), cut failed calls from **`35.6%` (`48/135`) to `1.4%` (`1/74`)**, and cut cost to **`0.55x` (`$1.06` vs `$1.94`, cheaper on `30 / 30` questions)** — plus a **perfect `10.00 / 10`** across all 4 local multi-tool workflows (`0.60x` cost, `0.38x` reply chars).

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

GitHub Output Tokens     v20.3.2 (12) ██████████████████░░░░  51.6k    (0.92x gh · 0.81x v19)
(lower is better)        gh CLI       ████████████████████░░  56.3k
                         v19.1.0 (8)  ██████████████████████  63.1k

Cached MCP Prefix        gh CLI       ███░░░░░░░░░░░░░░░░░░░   4.3k    (Bash only)
(lower is better)        v20 (github) █████████░░░░░░░░░░░░░  12.0k    (6 GitHub tools)
                         v20.3.2 (12) ███████████████░░░░░░░  21.3k    (-30.3% vs v19, +4 tools)
                         v19.1.0 (8)  ██████████████████████  30.5k

Local Tool Time (30q)    v20.3.2 (12) ██░░░░░░░░░░░░░░░░░░░░    6 s    (7.1x faster · 0.14x, 29/30)
(lower is better)        v19.1.0 (8)  ██████████████████████   56 s

Local Reply Chars (30q)  v20.3.2 (12) ████████░░░░░░░░░░░░░░ 121.5k    (3.0x smaller · 0.33x, 29/30)
(lower is better)        v19.1.0 (8)  ██████████████████████ 335.9k

Local Failed Calls (30q) v20.3.2 (12) █░░░░░░░░░░░░░░░░░░░░░   1.4%    (1/74 failed)
(lower is better)        v19.1.0 (8)  ██████████████████████  35.6%    (48/135 failed)

Local Model Cost (30q)   v20.3.2 (12) ████████████░░░░░░░░░░  $1.06    (0.55x · cheaper on 30/30!)
(lower is better)        v19.1.0 (8)  ██████████████████████  $1.94
```

---

## 1. Key takeaways across all three agents

1. **`v20.3.2` (12 tools) is the fastest, most reliable, and most factually accurate agent on GitHub:**
   - Finishes all 30 GitHub questions in **`588 s` wall time / `82 s` tool time** with a **`1.1%` call failure rate** (`1/94`) — faster and `10x` more reliable than `gh` CLI (`614 s` wall, `117 s` tool time, `11.1%` failures) and `v19.1.0` (`686 s` wall, `124 s` tool time, `2.1%` failures), while producing the **fewest output tokens (`51.6k`)** and **fewest agent-turn tokens (`11.3k`)** of all three agents.
   - In simultaneous 3-way blind `claude-opus-5-5` grading (`X / Y / Z` + reverse-order swap confirmation), `v20.3.2` verifies **more atomic facts (`242` right) with `0` wrong facts** than both `gh` CLI (`234` right, `3` wrong) and `v19.1.0` (`220` right, `4` wrong), tying `gh` CLI on overall score (`8.73` vs `8.77`, `27 / 30` tied) and beating `v19.1.0` (`7.95`) by **`+0.78` points (`6W–24T–0L`)**.
2. **Once MCP schemas and instructions are cached, MCP overhead is pennies (`+$0.009`/question over `gh` CLI):**
   - Provider billing fits exact token pricing across all 306 sessions (`0.00%` error): **`$2.00/M`** uncached input, **`$4.00/M`** 1-hour cache write, **`$0.10/M`** cache read (**95–97.5% discount**), and **`$10.00/M`** output.
   - Even with **12 tools** loaded, `v20.3.2`'s `21.3k` cached schema prefix plus multi-turn conversation re-reads add only **`+$0.19` across all 30 GitHub questions** (`$0.26` vs `gh`'s `$0.07`, or `$0.006`/question), while cutting `v19.1.0`'s cached schema footprint by **`30.3%`** despite adding 4 tools (`astSearch`, `structureSearch`, and split GitHub tools). With `OCTOCODE_TOOLS_PRESET=github` (`6` tools), cached re-reads drop to **`$0.17`** across 30 questions (`+$0.003`/question over `gh`).
   - In a continuous multi-question session, `v20.3.2`'s `~890`-token `initialize.instructions` block is also read from prompt cache (`$0.10/M`) instead of written once per fresh `claude -p` invocation (`-$0.104` across 30 questions), bringing warm continuous-session cost to **`$1.48` (`$0.049`/question)** vs `gh` CLI's **`$1.19` (`$0.040`/question)** and `v19.1.0`'s **`$2.08` (`$0.069`/question)**.
   - The remaining difference vs `gh` CLI is strictly **source-read text (`127.9k` vs `85.7k` reply tokens)**: `gh` strips context through `grep -n` / `sed -n` shell pipelines (at the cost of `11.1%` command failures and `+30.6%` larger agent-turn commands), whereas `v20.3.2` returns exact numbered source windows with **`0.00%` walk-page line repeats** (`3.09%` total repeated source lines across tools).
3. **Across the complete 68-question benchmark (30 GitHub + 30 Local + 8 Workflows), `v20.3.2` dominates `v19.1.0` on every single dimension:**
   - **Blind quality:** **`9.43` vs `8.77`** (**`13` wins, `55` ties, `0` losses**; `67 / 68` answers `>= 8`; **`0` wrong atomic facts across all 68 answers** vs `10` wrong on `v19.1.0`).
   - **Local code on disk (30 questions):** **`9.97 / 10`** blind score (`29 / 30` scored `10/10`), **`7.1x` faster tool execution** (`0.14x`, `6 s` vs `56 s`, `29/30` faster), **`0.33x` reply characters** (`29/30` smaller), **`1.4%` vs `35.6%` failed calls**, and **`0.55x` cost (cheaper on `30 / 30` — every single local question)**.
   - **Multi-tool workflows (8 workflows):** **`10.00 / 10`** on all 4 local workflows (`0.60x` cost, `0.38x` reply chars), **`9.50` vs `8.88`** against `v19.1.0` on 4 GitHub workflows (`0.61x` cost, `0.36x` reply chars), and **`9.25` vs `9.13`** against `gh` CLI under `OCTOCODE_TOOLS_PRESET=github` (`0%` vs `23.5%` failed calls, `20.4%` faster wall time).
4. **End-to-end tool & security quality checks pass `100%` (`36 / 36` cases, `426 / 426` checks, `0` failed):** Every one of the 17 tools passes live CLI = MCP parity, full cursor-walk reconstruction (`0.00%` repeated walk lines), external oracle checks (`gh api`, npm, OSV, `deps.dev`), `10 / 10` preset & allowlist isolation checks (`0` disabled-tool leaks), `190 / 190` secret-redaction and path-policy checks, and `27 / 27` skill validations ([SCORECARD.md](SCORECARD.md)).

---

## 2. Executive summary across all suites

### A. 3-way GitHub research (30 canonical questions, simultaneous 3-way blind grading on Claude Code `2.1.339`)

| Pillar · Metric | `gh` CLI (`2.96.0`, read-only) | `octocode-mcp` `v19.1.0` (`8` tools) | `@octocodeai/octocode-mcp` `v20.3.2` (`12` tools) | `v20.3.2` (`github` `6` tools)* | Paired `v20 (12) / v19` (`95%` CI) | Paired `v20 (12) / gh` (`95%` CI) |
|---|---:|---:|---:|---:|---:|---:|
| **Quality · Blind Opus score (0–10 mean)** | `8.77` (`28/30 >= 8`) | `7.95` (`21/30 >= 8`) | **`8.73` (`27/30 >= 8`)** | `8.23` (`23/30 >= 8`) | **`+0.78` pts** (`6W–24T–0L`**) | Parity (`-0.04`, `27/30` tied) |
| **Quality · Atomic facts (right / wrong / unsup.)** | `234 / 3 / 5` (`40` miss) | `220 / 4 / 7` (`51` miss) | **`242 / 0 / 2` (`38` miss)** | `229 / 5 / 4` (`44` miss) | **`+22` right, `0` wrong** | **`+8` right, `0` vs `3` wrong** |
| **Reliability · Tool calls (failed)** | `108` (`12` · `11.1%`) | `96` (`2` · `2.1%`) | **`94` (`1` · `1.1%`)** | `122` (`3` · `2.5%`) | **`0.97x`** (`0.86–1.11`) | **`0.88x`** (`10x` safer) |
| **Reliability · Rate limits / Timeouts / Empty** | `0 / 0 / 0` | `0 / 0 / 0` | **`0 / 0 / 0`** | **`0 / 0 / 0`** | **100% clean** | **100% clean** |
| **Speed · Model turns** | `121` | **`105`** | `110` | `114` | `1.08x` (`0.99–1.19`) | **`0.93x`** (`0.83–1.04`) |
| **Speed · Tool latency (median / total)** | `3.82 s` / `117 s` | `3.66 s` / `124 s` | **`2.41 s` / `82 s`** | **`2.33 s` / `79 s`** | **`0.61x`** (`0.52–0.71`, `27/30`) | **`0.64x`** (`0.55–0.77`, `24/30`) |
| **Speed · Wall time (median / total)** | `18.75 s` / `614 s` | `22.00 s` / `686 s` | **`18.65 s` / `588 s`** | `20.40 s` / `595 s` | **`0.84x`** (`0.78–0.91`, `23/30`) | **`0.96x`** (`0.88–1.04`, `17/30`) |
| **Cached MCP · First-call cached prefix** | **`4,259` tok** (`0` cold) | `30,514` tok (`0` cold) | `21,281` tok (`0` cold) | `11,964` tok (`0` cold) | **`0.70x`** (`-30.3%` schema) | Cached at `$0.10/M` |
| **Payload · Reply characters (median / total)** | **`4,425` / `187,561`** | `11,583` / `463,801` | `5,555` / `266,301` | `6,466` / `253,186` | **`0.51x`** (`0.41–0.63`, `27/30`) | `1.41x` (`v19` `2.75x`) |
| **Payload · Repeated source lines (walk pages)** | not numbered | not numbered | **`3.09%` (`0.00%` walk)** | `4.20%` (`0.00%` walk) | **`0` paging defects** | **`0` paging defects** |
| **Tokens · New input (total)** | **`137,330`** (`$0.55`) | `274,705` (`$1.10`) | `201,271` (`$0.80`) | `200,461` (`$0.80`) | **`0.75x`** (`0.67–0.84`, `24/30`) | `1.46x` (`v19` `1.95x`) |
| ↳ *Tool replies (`replies`)* | **`85,692`** | `219,025` | `127,941` | `127,134` | **`-41.6%` reply tokens** | `1.49x` |
| ↳ *Agent's own turns (`modelsOwnTurns`)* | `16,271` | `12,031` | **`11,291`** | `14,050` | **`-6.2%`** | **`-30.6%`** |
| ↳ *Turn-1 prompt + MCP `instructions`* | `35,367` | `43,649` | `62,039` | `59,277` | — | `~890` tok/q cached in session |
| **Tokens · Cached re-reads (`$0.10/M`)** | **`742,720`** (`$0.07`) | `3,508,833` (`$0.35`) | `2,636,582` (`$0.26`) | `1,692,343` (`$0.17`) | **`0.78x`** (`0.71–0.86`, `23/30`) | `3.79x` (`+$0.19` total) |
| **Tokens · Output (`$10.00/M`)** | `56,307` (`$0.56`) | `63,145` (`$0.63`) | **`51,625` (`$0.52`)** | `57,471` (`$0.57`) | **`0.81x`** (`0.74–0.88`, `24/30`) | **`0.92x`** (`0.84–0.99`, `19/30`) |
| **Cost · Isolated fresh-process total** | **`$1.19`** | `$2.08` | `$1.58` | `$1.55` | **`0.77x`** (`0.71–0.84`, `25/30`) | `1.35x` (`v19` `1.75x`) |
| **Cost · Warm continuous-session total** | **`$1.19`** (`$0.040`/q) | `$2.08` (`$0.069`/q) | **`$1.48` (`$0.049`/q)** | **`$1.45` (`$0.048`/q)** | **`0.71x`** (`-29%` cost) | **`1.24x`** (`+$0.009`/q) |
| **Cost · Price of one extra model turn** | **`$0.0053`** | `$0.0095` | `$0.0072` | `$0.0066` | **`-24.2%`/turn** | `+$0.0019`/turn |

**The `v20.3.2` (`github` 6-tool preset) column comes from the dedicated 2-way round against `gh` CLI ([manifest](../../../harness/rounds/20.3.2-2026-12-08-gh.json), where `gh` CLI scored `8.65`). **In the 2-way `v20.3.2` vs `v19.1.0` round ([manifest](../../../harness/rounds/20.3.2-2026-12-08-v19.json)), `v20.3.2` scored **`8.80` vs `8.10`** (`29 / 30 >= 8`, `7W–23T–0L`).*

### B. Complete 68-question head-to-head: `@octocodeai/octocode-mcp@20.3.2` (12 tools) vs `octocode-mcp@19.1.0` (8 tools)

| Suite · Metric | `octocode-mcp` `v19.1.0` (`8` tools) | `@octocodeai/octocode-mcp` `v20.3.2` (`12` tools) | Paired `v20 / v19` (`95%` CI) | `v20.3.2` win rate |
|---|---:|---:|---:|---:|
| **All 68 questions (30 GitHub + 30 Local + 8 Workflows)** | | | | |
| **Blind Opus quality (0–10 mean / `>= 8` / `10/10`)** | `8.77` (`56/68` · `32` tens) | **`9.43` (`67/68` · `41` tens)** | **`+0.66` pts** | **`13W–55T–0L`** (`0` losses) |
| **Atomic facts across 43 rubric-keyed questions** | `265` right · **`10` wrong** · `4` unsup. | **`284` right · `0` wrong** · `3` unsup. | **`+19` right, `0` wrong** | **`100%` zero-hallucination** |
| **Tool calls (failed)** | `278` (`58` · **`20.9%`**) | **`206` (`6` · `2.9%`)** | **`0.71x`** (`0.62–0.81`) | **`38 / 68`** (`7x` fewer fails) |
| **Model turns** | `275` | **`233`** | **`0.85x`** (`0.77–0.93`) | **`32 / 68`** (`19` ties) |
| **Tool latency (median / total)** | `2.66 s` / `223 s` | **`1.06 s` / `122 s`** | **`0.31x`** (`0.23–0.39`) | **`63 / 68`** (**`3.2x` faster**) |
| **Session wall time (median / total)** | `20.25 s` / `1,539 s` | **`14.60 s` / `1,135 s`** | **`0.71x`** (`0.65–0.77`) | **`58 / 68`** (`1` tie) |
| **Reply characters (median / total)** | `10,888` / `1,061,678` | **`4,332` / `480,554`** | **`0.41x`** (`0.35–0.47`) | **`63 / 68`** (**`2.4x` smaller**) |
| **Repeated source lines (walk pages)** | not numbered | **`3.55%` (`0.00%` walk)** | **`0` walk-page repeats** | **`68 / 68`** |
| **New input tokens** | `659,457` | **`403,269`** | **`0.65x`** (`0.58–0.71`) | **`60 / 68`** |
| **Cached re-read tokens (`$0.10/M`)** | `9,493,419` (`$0.95`) | **`5,576,512` (`$0.56`)** | **`0.59x`** (`0.53–0.66`) | **`61 / 68`** |
| **Output tokens (`$10.00/M`)** | `145,243` (`$1.45`) | **`103,201` (`$1.03`)** | **`0.70x`** (`0.64–0.76`) | **`59 / 68`** |
| **Total model cost (isolated / warm session)** | `$5.04` / `$5.04` | **`$3.20` / `$2.97`** | **`0.65x`** (`0.59–0.70`; **`0.59x` warm**) | **`61 / 68`** |

### C. Local code on disk (all 30 `local-core` questions over 15 pinned clones; `gh` CLI cannot run)

| Metric | `octocode-mcp` `v19.1.0` (`8` tools) | `@octocodeai/octocode-mcp` `v20.3.2` (`12` tools) | Paired `v20 / v19` (`95%` CI) | `v20.3.2` wins |
|---|---:|---:|---:|---:|
| **Blind Opus quality (0–10 mean / `>= 8` / `10/10`)** | `9.40` (`27/30 >= 8` · `25` tens) | **`9.97` (`30/30 >= 9` · `29` tens)** | **`+0.57` pts** | **`4W–26T–0L`** (`0` losses) |
| **Atomic facts (13 rubric-keyed local questions)** | `37` right · `1` miss · **`5` wrong** | **`42` right · `1` miss · `0` wrong** | **`12 / 13` perfect answers** | **`0` wrong facts** |
| **Tool calls (failed)** | `135` (`48` · **`35.6%`**)* | **`74` (`1` · `1.4%`)** | **`0.52x`** (`0.42–0.63`) | **`25 / 30`** (`4` ties) |
| **Model turns** | `127` | **`84`** | **`0.65x`** (`0.56–0.75`) | **`22 / 30`** (`6` ties) |
| **Tool latency (median / total)** | `1.05 s` / `56 s` | **`0.17 s` / `6 s`** | **`0.14x`** (`0.10–0.22` · **`7.1x` faster**) | **`29 / 30`** |
| **Session wall time (median / total)** | `19.10 s` / `598 s` | **`11.70 s` / `353 s`** | **`0.59x`** (`0.52–0.67`) | **`29 / 30`** |
| **Reply characters (median / total)** | `10,127` / `335,893` | **`3,510` / `121,532`** | **`0.33x`** (`0.26–0.41` · **`3.0x` smaller**) | **`29 / 30`** |
| **New input tokens** | `234,780` | **`132,541`** | **`0.58x`** (`0.50–0.67`) | **`29 / 30`** |
| **Cached re-read tokens (`$0.10/M`)** | `4,299,859` | **`1,942,180`** | **`0.45x`** (`0.38–0.52`) | **`30 / 30`** |
| **Output tokens (`$10.00/M`)** | `57,105` | **`33,470`** | **`0.59x`** (`0.53–0.67`) | **`30 / 30`** |
| **Model cost (isolated / warm session)** | `$1.94` / `$1.94` | **`$1.06` / `$0.96`** | **`0.55x`** (`0.48–0.62`; **`0.49x` warm**) | **`30 / 30`** |

**Of `v19.1.0`'s 48 failed local calls, 36 were `pathValidationFailed` attempts to read `.git/HEAD` or `packed-refs` to recover the commit SHA — which `v20.3.2` states automatically once per local reply.*

### D. Multi-tool workflows (4 GitHub workflows + 4 Local workflows = 8 end-to-end workflows)

| Workflow Suite · Metric | `gh` CLI (`2.96.0`) | `v19.1.0` (`8` tools) | `v20.3.2` (`12` tools) | `v20.3.2` (`github` `6` tools) | Key comparison (`95%` CI) |
|---|---:|---:|---:|---:|---|
| **GitHub workflows (4 multi-step questions)** | | | | | |
| **Blind Opus quality (3-way / 2-way mean)** | `9.50` / `9.13` | `8.50` / `8.88` | **`9.25` / `9.50`** | **`—` / `9.25`** | `v20 (6)` beats `gh` **`9.25 vs 9.13`**; `v20 (12)` beats `v19` **`+0.75`** |
| **Tool calls (failed)** | `17` (`4` · **`23.5%`**) | `18` (`0`) | `16` (`2`) | **`11` (`0` · `0.0%`)** | `v20 (6) / gh` **`0.69x`** (`0%` vs `23.5%` failed) |
| **Tool latency / Wall time (total)** | `20 s` / `80 s` | `15 s` / `104 s` | **`9 s` / `70 s`** | **`10 s` / `64 s`** | **`-20.4%` faster** than `gh`; **`-32.7%` faster** than `v19` |
| **Reply characters (total)** | **`21,494`** | `115,446` | `29,393` | `27,877` | `v20 (12) / v19` **`0.36x`** (`0.17–0.82`, `3/4` smaller) |
| **Model cost (isolated / warm session)** | **`$0.14` / `$0.14`** | `$0.44` / `$0.44` | `$0.21` / `$0.19` | `$0.17` / **`$0.15`** | `v20 (12) / v19` **`0.61x`**; `v20 (6)` `+$0.003`/wf over `gh` |
| **Local workflows (4 multi-step questions: LSP + AST + text)** | | | | | |
| **Blind Opus quality (0–10 mean)** | — | `9.00` (`1` ten) | **`10.00` (`4 / 4` tens)** | — | **Perfect `40 / 40`** (`+1.00` pt, `1W–3T–0L`) |
| **Tool calls (failed)** | — | `29` (`8` · **`27.6%`**) | **`22` (`2` · `9.1%`)** | — | **`0.69x`** (`0.47–1.07`, `3/4` fewer) |
| **Tool latency / Wall time (total)** | — | `27 s` / `150 s` | **`24 s` / `124 s`** | — | Median tool latency **`0.68 s` vs `3.49 s`** |
| **Reply characters (total)** | — | `146,538` | **`63,328`** | — | **`0.38x`** (`0.23–0.65`, **`4 / 4` smaller**) |
| **New input / Cached re-read / Output** | — | `83.9k` / `934k` / `15.4k` | **`43.7k` / `624k` / `11.6k`** | — | **`0.52x` / `0.62x` / `0.78x`** (`4/4` lower input & cache) |
| **Model cost** | — | `$0.58` | **`$0.35`** | — | **`0.60x`** (`0.39–0.89`) |

---

## 3. Served MCP surface on connect & prompt-cache economics

Measured live over stdio JSON-RPC (`initialize` + `tools/list`) on published `@octocodeai/octocode-mcp@20.3.2` and `octocode-mcp@19.1.0`, paired with exact provider `cache_read_input_tokens` on Turn 1 of every warmed Claude Code `2.1.339` session:

| Setup / Preset | Tools listed | `tools/list` JSON Schema | `initialize` instructions | Total MCP connect wire | Turn-1 cached prefix (incl. host) | Per-turn cache-read cost (`$0.10/M`) |
|---|---:|---:|---:|---:|---:|---:|
| **`gh` CLI (Bash shell only, no MCP)** | `1` (`Bash`) | — | — | `0` chars | **`4,259` tok** | `$0.00043` / turn |
| **Octocode `v20.3.2` · `local` preset** | `5` | **`20,794` chars** | `2,972` chars | **`23,766` chars** | ~`11,900` tok | `$0.00119` / turn |
| **Octocode `v20.3.2` · `github` preset** | `6` | `21,028` chars | `2,946` chars | `23,974` chars | **`11,964` tok** | **`$0.00120` / turn** |
| **Octocode `v20.3.2` · `default` (GitHub + 8 registries)** | `7` | `23,628` chars | `3,024` chars | `26,652` chars | ~`12,650` tok | `$0.00127` / turn |
| **Octocode `v20.3.2` · shared benchmark (`12` tools)** | **`12`** | **`43,585` chars** | `3,361` chars | **`46,946` chars** | **`21,281` tok** | **`$0.00213` / turn** |
| **Octocode `v20.3.2` · `full` preset (no `clasify` key)** | `14` | `49,515` chars | `3,525` chars | `53,040` chars | ~`22,900` tok | `$0.00229` / turn |
| **Octocode `v20.3.2` · `full` + `clasify` key** | **`15`** | `59,273` chars | `3,845` chars | `63,118` chars | ~`25,500` tok | `$0.00255` / turn |
| **Octocode `v19.1.0` · shared benchmark (`8` tools)** | `8` | `69,834` chars | `1,644` chars | `71,478` chars | `30,514` tok | `$0.00305` / turn |
| **Octocode `v19.1.0` · all tools (`10` tools)** | `10` | `84,691` chars | `1,644` chars | `86,335` chars | ~`34,800` tok | `$0.00348` / turn |

**Why prompt caching changes MCP benchmarking:**
- **`34.3%` smaller connect wire with 50% more tools:** `v20.3.2`'s 12-tool surface (`46,946` chars / `21,281` cached tokens) is **`24.5 KB` smaller** than `v19.1.0`'s 8-tool surface (`71,478` chars / `30,514` cached tokens), and even `v20.3.2`'s full 15-tool surface (`63,118` chars) is **`26.9%` smaller** than `v19.1.0`'s 10-tool surface (`86,335` chars).
- **Zero disabled-tool instruction leaks:** Verified across all 10 configuration combinations — `initialize.instructions` dynamically omits every tool not listed in `tools/list`.
- **`$0.0008`–`$0.0017` per turn for full MCP schemas:** Because MCP clients keep `tools/list` in the cached system prefix (`ephemeral_1h_input_tokens` in Claude Code, read at `$0.10/M`), carrying 6 typed GitHub tools adds **`$0.00077`/turn** over bare `Bash`, and carrying 12 GitHub + local + clone + LSP tools adds **`$0.00170`/turn** — paid back immediately whenever structured tools avoid one extra turn (`$0.0064`–`$0.0079`/turn) or one failed shell pipeline.

---

## 4. Where tokens and characters go (tool & field ledger)

| Scope · Agent | Top tools / commands by reply characters (calls · failed · chars · attributed new tokens) |
|---|---|
| **All 68 questions · `v20.3.2` (`12` tools)** | `ghGetFileContent` (`46` calls · `1` fail · `160,543` chars · `75,783` tok · **`33.4%`**), `ghGetHistoryItem` (`17` · `2` · `84,815` chars · `41,896` tok · **`17.6%`**), `localSearch` (`52` · `2` · `81,299` chars · `43,414` tok · **`16.9%`**), `localFetch` (`21` · `0` · `66,118` chars · `30,330` tok · **`13.8%`**), `ghSearchCode` (`31` · `0` · `39,103` chars · `18,867` tok), `astSearch` (`12` · `1` · `19,269` chars · `10,080` tok), `lspSearch` (`5` · `0` · `14,325` chars · `8,303` tok), `structureSearch` (`7` · `0` · `5,422` chars), `ghStructure` (`8` · `0` · `5,411` chars), `ghSearchHistory` (`3` · `0` · `2,953` chars), `ghSearchRepo` (`3` · `0` · `939` chars), `ghCloneRepo` (`1` · `0` · `357` chars). JSON syntax & keys: only **`10.3%`** (`49,731 / 480,554` chars) vs `v19.1.0`'s **`23.7%`** (`252,085 / 1,061,678` chars — **`-80.3%` framing overhead**)! |
| **All 68 questions · `v19.1.0` (`8` tools)** | `localSearch` (`89` · `24` fail · `295,551` chars · `148,552` tok), `ghGetFileContent` (`42` · `0` · `229,284` chars · `109,928` tok), `localGetFileContent` (`62` · `32` fail · `218,108` chars · `107,247` tok), `ghGetHistoryItem` (`21` · `0` · `196,000` chars · `93,411` tok), `ghSearchHistory` (`27` · `0` · `51,328` chars), `ghSearch` (`18` · `0` · `37,532` chars), `lspGetSemantics` (`2` · `0` · `20,391` chars), `ghCloneRepo` (`17` · `2` fail · `13,484` chars). |
| **34 GitHub + workflow questions · `gh` CLI (`2.96.0`)** | `125` Bash pipelines (`16` failed · **`12.8%`**: `10` host permission refusals on disallowed shell constructs, `2` HTTP 404s, `2` exit-1 pipeline failures, `2` read-only wrapper refusals); `209,055` reply chars (`95,459` tok) + `18,831` agent-turn command tokens. |

---

## 5. Full per-question ledger — GitHub research (30 questions, simultaneous 3-way blind + `github` preset)

Every question links to its prompt and its fact-level verification rubric. The first three rows of each question (`gh` CLI, `v19.1.0` 8 tools, and `v20.3.2` 12 tools) show **simultaneous 3-way blind `claude-opus-5-5` scores (`0–10`) and atomic fact counts (`right/total`)** with swap confirmation ([3-way manifest](../../../harness/rounds/20.3.2-2026-12-08-three-way.json)); the fourth row shows `v20.3.2` under `OCTOCODE_TOOLS_PRESET=github` (`6` tools) from its dedicated 2-way round against `gh` CLI ([gh manifest](../../../harness/rounds/20.3.2-2026-12-08-gh.json)).

| Question & Rubric | Arm | Blind Score (Facts) | Turns | Calls (Fail) | Tool Time | Wall Time | Reply Chars | New In Tok | Cache-Read | Out Tok | Cost |
|---|---|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| [Next.js route-regex result](../../../questions/github/Q1.md) ([key](../../../questions/github/answers/Q1.md)) | `gh` CLI | `10/10` (`5/7`) | `3` | `2` (`0`) | `3.60s` | `12.9s` | `2,411` | `4,276` | `13.3k` | `791` | `$0.0263` |
| ↳ *GitHub* | `v19.1.0` (8 tools) | `9/10` (`5/7`) | `3` | `3` (`0`) | `2.24s` | `14.2s` | `6,478` | `4,811` | `94.8k` | `1,172` | `$0.0404` |
| ↳ *GitHub* | **`v20.3.2` (12 tools)** | **`10/10`** (`6/7`) | `3` | **`2` (`0`)** | **`1.17s`** | **`10.9s`** | **`4,168`** | **`4,160`** | `68.1k` | **`660`** | **`$0.0300`** |
| ↳ *GitHub* | `v20.3.2` (`github` 6) | `9/10` (`5/7`) | `3` | `2` (`0`) | `1.23s` | `9.7s` | `4,257` | `5,851` | `38.1k` | `685` | `$0.0341` |
| [Repository discovery and bounded absence](../../../questions/github/Q2.md) ([key](../../../questions/github/answers/Q2.md)) | `gh` CLI | `8/10` (`5/8`) | `6` | `8` (`2`) | `5.41s` | `22.9s` | `499` | `2,895` | `34.0k` | `2,009` | `$0.0350` |
| ↳ *GitHub* | `v19.1.0` (8 tools) | `8/10` (`5/8`) | `5` | `4` (`1`) | `4.90s` | `23.9s` | `8,866` | `6,920` | `166.1k` | `1,973` | `$0.0640` |
| ↳ *GitHub* | **`v20.3.2` (12 tools)** | **`8/10`** (`5/8`) | `4` | **`4` (`0`)** | **`3.32s`** | **`18.0s`** | **`2,252`** | **`4,044`** | `92.6k` | **`1,340`** | **`$0.0388`** |
| ↳ *GitHub* | `v20.3.2` (`github` 6) | `5.5/10` (`4/8`) | `3` | `4` (`0`) | `2.42s` | `13.9s` | `1,007` | `3,075` | `40.5k` | `1,121` | `$0.0276` |
| [Flask route history](../../../questions/github/Q3.md) ([key](../../../questions/github/answers/Q3.md)) | `gh` CLI | `8/10` (`8/11`) | `3` | `3` (`2`) | `2.38s` | `15.7s` | `3,992` | `3,329` | `16.8k` | `1,306` | `$0.0280` |
| ↳ *GitHub* | `v19.1.0` (8 tools) | `9/10` (`10/11`) | `3` | `3` (`0`) | `2.39s` | `15.3s` | `7,529` | `5,288` | `97.1k` | `1,411` | `$0.0450` |
| ↳ *GitHub* | **`v20.3.2` (12 tools)** | **`8/10`** (`7/11`) | `3` | **`3` (`0`)** | **`1.41s`** | **`14.5s`** | **`4,138`** | **`4,508`** | `70.1k` | **`1,294`** | **`$0.0380`** |
| ↳ *GitHub* | `v20.3.2` (`github` 6) | `9/10` (`9/11`) | `3` | `3` (`0`) | `1.18s` | `13.8s` | `4,025` | `4,471` | `41.9k` | `1,407` | `$0.0361` |
| [Axios redirect implementation across repositories](../../../questions/github/Q4.md) ([key](../../../questions/github/answers/Q4.md)) | `gh` CLI | `8/10` (`9/10`) | `4` | `3` (`0`) | `4.34s` | `19.7s` | `5,929` | `3,922` | `24.7k` | `1,580` | `$0.0339` |
| ↳ *GitHub* | `v19.1.0` (8 tools) | `6/10` (`7/10`) | `4` | `4` (`0`) | `7.00s` | `24.6s` | `15,929` | `9,784` | `133.4k` | `2,175` | `$0.0742` |
| ↳ *GitHub* | **`v20.3.2` (12 tools)** | **`8/10`** (`9/10`) | `5` | **`4` (`0`)** | **`2.71s`** | **`25.2s`** | **`12,839`** | **`8,474`** | `124.2k` | **`2,434`** | **`$0.0706`** |
| ↳ *GitHub* | `v20.3.2` (`github` 6) | `6/10` (`7/10`) | `6` | `9` (`0`) | `2.23s` | `30.5s` | `9,834` | `8,214` | `93.4k` | `3,007` | `$0.0722` |
| [Vue hydration diff review](../../../questions/github/Q5.md) ([key](../../../questions/github/answers/Q5.md)) | `gh` CLI | `10/10` (`10/10`) | `4` | `3` (`1`) | `2.69s` | `32.2s` | `22,120` | `10,628` | `25.4k` | `3,398` | `$0.0790` |
| ↳ *GitHub* | `v19.1.0` (8 tools) | `10/10` (`10/10`) | `2` | `1` (`0`) | `1.94s` | `28.7s` | `45,694` | `20,472` | `62.4k` | `3,398` | `$0.1221` |
| ↳ *GitHub* | **`v20.3.2` (12 tools)** | **`9/10`** (`9/10`) | `4` | **`3` (`0`)** | **`1.69s`** | **`27.7s`** | **`17,815`** | **`10,515`** | `97.2k` | **`2,720`** | **`$0.0790`** |
| ↳ *GitHub* | `v20.3.2` (`github` 6) | `9/10` (`9/10`) | `5` | `4` (`1`) | `1.41s` | `26.5s` | `18,623` | `10,955` | `78.6k` | `2,762` | `$0.0793` |
| [Express router cross-repository trace](../../../questions/github/Q6.md) ([key](../../../questions/github/answers/Q6.md)) | `gh` CLI | `7.5/10` (`4/7`) | `4` | `3` (`1`) | `5.16s` | `17.6s` | `1,838` | `2,432` | `21.5k` | `1,218` | `$0.0240` |
| ↳ *GitHub* | `v19.1.0` (8 tools) | `9/10` (`6/7`) | `5` | `5` (`0`) | `3.98s` | `20.7s` | `10,911` | `7,305` | `171.8k` | `1,422` | `$0.0606` |
| ↳ *GitHub* | **`v20.3.2` (12 tools)** | **`9.5/10`** (`6/7`) | `5` | **`6` (`1`)** | **`5.93s`** | **`20.4s`** | **`6,010`** | **`5,471`** | `118.8k` | **`1,392`** | **`$0.0477`** |
| ↳ *GitHub* | `v20.3.2` (`github` 6) | `9/10` (`6/7`) | `6` | `8` (`0`) | `4.83s` | `22.7s` | `5,389` | `5,617` | `87.6k` | `1,833` | `$0.0495` |
| [Zustand's Next.js integration contract](../../../questions/github/Q7.md) ([key](../../../questions/github/answers/Q7.md)) | `gh` CLI | `8/10` (`7/9`) | `2` | `2` (`0`) | `2.78s` | `13.7s` | `2,440` | `2,560` | `9.6k` | `1,324` | `$0.0244` |
| ↳ *GitHub* | `v19.1.0` (8 tools) | `8/10` (`8/9`) | `2` | `2` (`0`) | `2.59s` | `15.3s` | `12,235` | `8,025` | `62.5k` | `1,373` | `$0.0521` |
| ↳ *GitHub* | **`v20.3.2` (12 tools)** | **`9/10`** (`8/9`) | `2` | **`1` (`0`)** | **`1.22s`** | **`12.7s`** | **`4,617`** | **`4,574`** | `44.6k` | **`1,062`** | **`$0.0334`** |
| ↳ *GitHub* | `v20.3.2` (`github` 6) | `9/10` (`8/9`) | `2` | `2` (`0`) | `1.50s` | `14.4s` | `3,415` | `4,085` | `25.8k` | `1,386` | `$0.0328` |
| [VS Code keybinding dispatch](../../../questions/github/Q8.md) ([key](../../../questions/github/answers/Q8.md)) | `gh` CLI | `9.5/10` (`4/7`) | `4` | `3` (`0`) | `4.01s` | `16.9s` | `1,788` | `2,669` | `21.2k` | `1,319` | `$0.0260` |
| ↳ *GitHub* | `v19.1.0` (8 tools) | `8.5/10` (`3/7`) | `3` | `3` (`0`) | `6.78s` | `17.6s` | `6,460` | `5,085` | `95.3k` | `1,166` | `$0.0415` |
| ↳ *GitHub* | **`v20.3.2` (12 tools)** | **`8/10`** (`3/7`) | `3` | **`2` (`0`)** | **`8.10s`** | **`19.3s`** | **`1,198`** | **`2,982`** | `68.3k` | **`1,058`** | **`$0.0293`** |
| ↳ *GitHub* | `v20.3.2` (`github` 6) | `8/10` (`4/7`) | `4` | `6` (`0`) | `3.26s` | `20.3s` | `3,172` | `4,977` | `55.9k` | `1,953` | `$0.0450` |
| [Fastify lifecycle contract](../../../questions/github/Q9.md) ([key](../../../questions/github/answers/Q9.md)) | `gh` CLI | `9/10` (`7/9`) | `2` | `2` (`0`) | `1.77s` | `8.9s` | `3,272` | `2,555` | `9.6k` | `743` | `$0.0186` |
| ↳ *GitHub* | `v19.1.0` (8 tools) | `9/10` (`8/9`) | `2` | `2` (`0`) | `2.48s` | `16.3s` | `9,344` | `5,558` | `62.5k` | `1,538` | `$0.0439` |
| ↳ *GitHub* | **`v20.3.2` (12 tools)** | **`9/10`** (`7/9`) | `3` | **`2` (`0`)** | **`1.28s`** | **`10.2s`** | **`3,621`** | **`3,784`** | `68.8k` | **`779`** | **`$0.0298`** |
| ↳ *GitHub* | `v20.3.2` (`github` 6) | `9/10` (`6/9`) | `3` | `3` (`0`) | `1.18s` | `12.0s` | `4,103` | `4,065` | `40.8k` | `1,082` | `$0.0312` |
| [Axios repository and Node entry chain](../../../questions/github/Q10.md) ([key](../../../questions/github/answers/Q10.md)) | `gh` CLI | `8/10` (`8/8`) | `4` | `4` (`0`) | `6.48s` | `22.6s` | `3,652` | `3,662` | `23.9k` | `1,770` | `$0.0347` |
| ↳ *GitHub* | `v19.1.0` (8 tools) | `9/10` (`8/8`) | `4` | `5` (`0`) | `4.54s` | `20.6s` | `11,488` | `7,767` | `133.7k` | `1,847` | `$0.0629` |
| ↳ *GitHub* | **`v20.3.2` (12 tools)** | **`9/10`** (`8/8`) | `4` | **`5` (`0`)** | **`2.33s`** | **`15.4s`** | **`5,100`** | **`5,254`** | `95.3k` | **`1,381`** | **`$0.0443`** |
| ↳ *GitHub* | `v20.3.2` (`github` 6) | `10/10` (`8/8`) | `5` | `8` (`1`) | `4.42s` | `22.0s` | `6,753` | `6,290` | `74.2k` | `2,002` | `$0.0526` |
| [Esbuild JavaScript-to-Go service boundary](../../../questions/github/Q11.md) ([key](../../../questions/github/answers/Q11.md)) | `gh` CLI | `10/10` (`10/10`) | `3` | `2` (`0`) | `2.97s` | `16.4s` | `3,697` | `3,237` | `16.1k` | `1,521` | `$0.0298` |
| ↳ *GitHub* | `v19.1.0` (8 tools) | `8/10` (`9/10`) | `6` | `6` (`1`) | `6.34s` | `29.7s` | `19,170` | `11,641` | `198.9k` | `2,741` | `$0.0938` |
| ↳ *GitHub* | **`v20.3.2` (12 tools)** | **`7/10`** (`9/10`) | `4` | **`3` (`0`)** | **`4.51s`** | **`21.1s`** | **`5,040`** | **`4,994`** | `92.9k` | **`1,561`** | **`$0.0449`** |
| ↳ *GitHub* | `v20.3.2` (`github` 6) | `8.5/10` (`9/10`) | `6` | `9` (`1`) | `5.03s` | `30.2s` | `8,151` | `7,766` | `91.9k` | `2,923` | `$0.0695` |
| [Stream and EventEmitter wiring](../../../questions/github/Q12.md) ([key](../../../questions/github/answers/Q12.md)) | `gh` CLI | `9/10` (`8/9`) | `3` | `3` (`0`) | `3.14s` | `15.3s` | `2,538` | `2,668` | `15.6k` | `1,560` | `$0.0278` |
| ↳ *GitHub* | `v19.1.0` (8 tools) | `8/10` (`7/9`) | `3` | `3` (`0`) | `3.76s` | `22.2s` | `10,739` | `6,829` | `98.2k` | `2,299` | `$0.0601` |
| ↳ *GitHub* | **`v20.3.2` (12 tools)** | **`8/10`** (`8/9`) | `3` | **`2` (`0`)** | **`1.09s`** | **`12.1s`** | **`2,091`** | **`3,354`** | `68.7k` | **`1,136`** | **`$0.0316`** |
| ↳ *GitHub* | `v20.3.2` (`github` 6) | `7/10` (`7/9`) | `2` | `1` (`0`) | `1.18s` | `12.0s` | `1,334` | `2,742` | `25.8k` | `1,139` | `$0.0249` |
| [Redis security issue and fix PR](../../../questions/github/Q13.md) ([key](../../../questions/github/answers/Q13.md)) | `gh` CLI | `10/10` (`10/10`) | `6` | `5` (`1`) | `8.83s` | `29.9s` | `12,163` | `7,709` | `40.8k` | `2,176` | `$0.0567` |
| ↳ *GitHub* | `v19.1.0` (8 tools) | `10/10` (`10/10`) | `3` | `2` (`0`) | `5.63s` | `22.4s` | `19,757` | `11,408` | `97.4k` | `1,470` | `$0.0701` |
| ↳ *GitHub* | **`v20.3.2` (12 tools)** | **`10/10`** (`10/10`) | `3` | **`2` (`0`)** | **`2.13s`** | **`16.3s`** | **`14,065`** | **`9,404`** | `69.4k` | **`1,400`** | **`$0.0585`** |
| ↳ *GitHub* | `v20.3.2` (`github` 6) | `10/10` (`10/10`) | `3` | `2` (`0`) | `2.90s` | `17.1s` | `11,185` | `7,946` | `41.2k` | `1,321` | `$0.0491` |
| [Vitest’s dependency on Vite](../../../questions/github/Q14.md) ([key](../../../questions/github/answers/Q14.md)) | `gh` CLI | `8.5/10` (`5/7`) | `3` | `2` (`0`) | `1.50s` | `11.0s` | `726` | `1,723` | `15.2k` | `890` | `$0.0173` |
| ↳ *GitHub* | `v19.1.0` (8 tools) | `2/10` (`2/7`) | `2` | `2` (`0`) | `2.44s` | `15.2s` | `6,703` | `5,207` | `62.5k` | `1,313` | `$0.0402` |
| ↳ *GitHub* | **`v20.3.2` (12 tools)** | **`9/10`** (`6/7`) | `3` | **`2` (`0`)** | **`1.00s`** | **`12.9s`** | **`4,888`** | **`5,216`** | `69.5k` | **`1,028`** | **`$0.0381`** |
| ↳ *GitHub* | `v20.3.2` (`github` 6) | `2/10` (`2/7`) | `2` | `1` (`0`) | `1.23s` | `8.6s` | `1,292` | `2,785` | `25.8k` | `670` | `$0.0204` |
| [Hono JSX array component PR](../../../questions/github/Q15.md) ([key](../../../questions/github/answers/Q15.md)) | `gh` CLI | `9/10` (`9/10`) | `5` | `5` (`0`) | `3.64s` | `23.1s` | `11,356` | `6,683` | `38.3k` | `1,829` | `$0.0488` |
| ↳ *GitHub* | `v19.1.0` (8 tools) | `9/10` (`9/10`) | `3` | `2` (`0`) | `2.94s` | `19.1s` | `18,221` | `9,609` | `99.4k` | `1,660` | `$0.0650` |
| ↳ *GitHub* | **`v20.3.2` (12 tools)** | **`8/10`** (`7/10`) | `4` | **`3` (`0`)** | **`2.60s`** | **`19.7s`** | **`8,946`** | **`6,432`** | `98.5k` | **`1,610`** | **`$0.0517`** |
| ↳ *GitHub* | `v20.3.2` (`github` 6) | `8/10` (`7/10`) | `3` | `2` (`0`) | `2.32s` | `16.0s` | `8,256` | `5,780` | `43.1k` | `1,143` | `$0.0389` |
| [ESLint parser dependency chain](../../../questions/github/Q16.md) ([key](../../../questions/github/answers/Q16.md)) | `gh` CLI | `8/10` (`5/8`) | `5` | `4` (`0`) | `4.52s` | `15.7s` | `2,776` | `3,047` | `28.1k` | `1,115` | `$0.0261` |
| ↳ *GitHub* | `v19.1.0` (8 tools) | `8/10` (`5/8`) | `4` | `4` (`0`) | `7.26s` | `21.2s` | `10,063` | `7,104` | `133.9k` | `1,314` | `$0.0549` |
| ↳ *GitHub* | **`v20.3.2` (12 tools)** | **`9/10`** (`6/8`) | `3` | **`3` (`0`)** | **`2.98s`** | **`12.0s`** | **`1,126`** | **`3,083`** | `68.5k` | **`845`** | **`$0.0276`** |
| ↳ *GitHub* | `v20.3.2` (`github` 6) | `8/10` (`6/8`) | `3` | `3` (`0`) | `3.03s` | `13.0s` | `1,222` | `3,009` | `40.3k` | `929` | `$0.0253` |
| [Next.js fetch request memoization](../../../questions/github/Q17.md) ([key](../../../questions/github/answers/Q17.md)) | `gh` CLI | `10/10` (`11/11`) | `3` | `2` (`0`) | `3.38s` | `20.1s` | `7,275` | `4,388` | `15.4k` | `2,037` | `$0.0395` |
| ↳ *GitHub* | `v19.1.0` (8 tools) | `9/10` (`10/11`) | `3` | `3` (`0`) | `5.86s` | `30.3s` | `12,010` | `7,329` | `95.4k` | `3,343` | `$0.0723` |
| ↳ *GitHub* | **`v20.3.2` (12 tools)** | **`10/10`** (`11/11`) | `4` | **`3` (`0`)** | **`3.80s`** | **`24.3s`** | **`8,940`** | **`6,395`** | `96.3k` | **`1,889`** | **`$0.0541`** |
| ↳ *GitHub* | `v20.3.2` (`github` 6) | `10/10` (`11/11`) | `5` | `6` (`0`) | `2.70s` | `25.9s` | `10,459` | `7,656` | `78.2k` | `2,484` | `$0.0633` |
| [Vite dependency-section membership](../../../questions/github/Q18.md) ([key](../../../questions/github/answers/Q18.md)) | `gh` CLI | `10/10` (`8/8`) | `3` | `2` (`0`) | `1.95s` | `16.3s` | `2,033` | `2,698` | `15.5k` | `1,713` | `$0.0295` |
| ↳ *GitHub* | `v19.1.0` (8 tools) | `10/10` (`8/8`) | `2` | `1` (`0`) | `2.82s` | `22.1s` | `7,172` | `5,672` | `62.5k` | `2,487` | `$0.0538` |
| ↳ *GitHub* | **`v20.3.2` (12 tools)** | **`10/10`** (`8/8`) | `3` | **`2` (`0`)** | **`1.12s`** | **`15.7s`** | **`2,155`** | **`3,754`** | `68.8k` | **`1,579`** | **`$0.0377`** |
| ↳ *GitHub* | `v20.3.2` (`github` 6) | `10/10` (`8/8`) | `3` | `2` (`0`) | `1.13s` | `13.9s` | `2,612` | `3,831` | `40.5k` | `1,343` | `$0.0328` |
| [Node child-process async and sync paths](../../../questions/github/Q19.md) ([key](../../../questions/github/answers/Q19.md)) | `gh` CLI | `9/10` (`8/9`) | `4` | `4` (`0`) | `4.04s` | `26.6s` | `5,196` | `4,458` | `22.2k` | `2,852` | `$0.0486` |
| ↳ *GitHub* | `v19.1.0` (8 tools) | `7/10` (`6/9`) | `4` | `4` (`0`) | `6.13s` | `29.1s` | `14,106` | `9,295` | `133.0k` | `2,828` | `$0.0787` |
| ↳ *GitHub* | **`v20.3.2` (12 tools)** | **`9/10`** (`8/9`) | `4` | **`4` (`0`)** | **`3.90s`** | **`29.1s`** | **`17,269`** | **`11,041`** | `99.5k` | **`2,998`** | **`$0.0841`** |
| ↳ *GitHub* | `v20.3.2` (`github` 6) | `7/10` (`7/9`) | `3` | `4` (`0`) | `4.41s` | `24.4s` | `6,594` | `6,175` | `40.7k` | `2,594` | `$0.0547` |
| [Actions toolkit exec output path](../../../questions/github/Q20.md) ([key](../../../questions/github/answers/Q20.md)) | `gh` CLI | `10/10` (`10/10`) | `3` | `2` (`0`) | `2.21s` | `16.2s` | `5,625` | `3,706` | `16.5k` | `1,685` | `$0.0333` |
| ↳ *GitHub* | `v19.1.0` (8 tools) | `10/10` (`10/10`) | `4` | `3` (`0`) | `3.57s` | `25.9s` | `13,536` | `7,812` | `132.1k` | `2,890` | `$0.0733` |
| ↳ *GitHub* | **`v20.3.2` (12 tools)** | **`10/10`** (`10/10`) | `4` | **`3` (`0`)** | **`2.50s`** | **`21.3s`** | **`7,541`** | **`5,847`** | `94.3k` | **`2,089`** | **`$0.0537`** |
| ↳ *GitHub* | `v20.3.2` (`github` 6) | `10/10` (`10/10`) | `4` | `3` (`0`) | `2.58s` | `22.7s` | `9,119` | `6,320` | `56.2k` | `2,034` | `$0.0512` |
| [LangChain createAgent flow and graph](../../../questions/github/Q21.md) ([key](../../../questions/github/answers/Q21.md)) | `gh` CLI | `8/10` (`10/11`) | `7` | `9` (`1`) | `7.83s` | `35.4s` | `17,815` | `10,458` | `59.6k` | `3,731` | `$0.0851` |
| ↳ *GitHub* | `v19.1.0` (8 tools) | `8/10` (`10/11`) | `7` | `6` (`0`) | `4.05s` | `41.6s` | `66,878` | `33,434` | `294.4k` | `4,719` | `$0.2103` |
| ↳ *GitHub* | **`v20.3.2` (12 tools)** | **`8/10`** (`10/11`) | `6` | **`7` (`0`)** | **`5.08s`** | **`32.9s`** | **`22,681`** | **`13,768`** | `169.7k` | **`3,195`** | **`$0.1040`** |
| ↳ *GitHub* | `v20.3.2` (`github` 6) | `9/10` (`10/11`) | `6` | `7` (`0`) | `5.34s` | `38.8s` | `37,035` | `20,273` | `129.2k` | `4,763` | `$0.1416` |
| [Axios release-range compare](../../../questions/github/Q22.md) ([key](../../../questions/github/answers/Q22.md)) | `gh` CLI | `9/10` (`5/9`) | `3` | `2` (`0`) | `4.12s` | `17.4s` | `7,354` | `5,493` | `18.5k` | `1,448` | `$0.0383` |
| ↳ *GitHub* | `v19.1.0` (8 tools) | `7/10` (`3/9`) | `3` | `2` (`0`) | `2.28s` | `16.6s` | `9,394` | `6,359` | `97.1k` | `1,387` | `$0.0490` |
| ↳ *GitHub* | **`v20.3.2` (12 tools)** | **`10/10`** (`8/9`) | `3` | **`2` (`0`)** | **`1.59s`** | **`17.1s`** | **`13,640`** | **`9,837`** | `75.2k` | **`1,350`** | **`$0.0604`** |
| ↳ *GitHub* | `v20.3.2` (`github` 6) | `9/10` (`7/9`) | `3` | `2` (`0`) | `1.69s` | `16.7s` | `13,640` | `9,676` | `47.0k` | `1,386` | `$0.0573` |
| [Linux write() syscall to VFS dispatch flow](../../../questions/github/Q23.md) ([key](../../../questions/github/answers/Q23.md)) | `gh` CLI | `10/10` (`12/12`) | `3` | `2` (`0`) | `2.22s` | `17.5s` | `5,739` | `4,750` | `17.0k` | `1,948` | `$0.0402` |
| ↳ *GitHub* | `v19.1.0` (8 tools) | `9/10` (`12/12`) | `3` | `3` (`0`) | `2.40s` | `20.2s` | `11,677` | `8,626` | `98.6k` | `2,406` | `$0.0684` |
| ↳ *GitHub* | **`v20.3.2` (12 tools)** | **`7.5/10`** (`11/12`) | `4` | **`3` (`0`)** | **`1.33s`** | **`24.0s`** | **`8,518`** | **`7,845`** | `96.3k` | **`2,657`** | **`$0.0676`** |
| ↳ *GitHub* | `v20.3.2` (`github` 6) | `8.5/10` (`11/12`) | `5` | `5` (`0`) | `1.23s` | `20.5s` | `6,338` | `6,684` | `76.4k` | `2,460` | `$0.0590` |
| [Axios buildFullPath blast radius](../../../questions/github/Q24.md) ([key](../../../questions/github/answers/Q24.md)) | `gh` CLI | `9/10` (`8/9`) | `5` | `4` (`2`) | `4.45s` | `24.8s` | `4,394` | `4,220` | `27.5k` | `2,423` | `$0.0438` |
| ↳ *GitHub* | `v19.1.0` (8 tools) | `10/10` (`9/9`) | `4` | `3` (`0`) | `3.50s` | `19.6s` | `7,789` | `5,617` | `129.9k` | `1,644` | `$0.0519` |
| ↳ *GitHub* | **`v20.3.2` (12 tools)** | **`9/10`** (`8/9`) | `3` | **`2` (`0`)** | **`2.48s`** | **`17.9s`** | **`4,412`** | **`4,796`** | `68.4k` | **`1,723`** | **`$0.0432`** |
| ↳ *GitHub* | `v20.3.2` (`github` 6) | `6/10` (`6/9`) | `3` | `2` (`0`) | `2.34s` | `22.3s` | `6,072` | `5,449` | `40.3k` | `2,180` | `$0.0476` |
| [Axios PR selected-patch and review thread](../../../questions/github/Q25.md) ([key](../../../questions/github/answers/Q25.md)) | `gh` CLI | `8/10` (`9/11`) | `5` | `4` (`0`) | `4.11s` | `25.7s` | `12,519` | `7,121` | `39.8k` | `2,131` | `$0.0537` |
| ↳ *GitHub* | `v19.1.0` (8 tools) | `9/10` (`10/11`) | `4` | `3` (`0`) | `3.32s` | `21.9s` | `13,596` | `8,305` | `134.2k` | `1,962` | `$0.0662` |
| ↳ *GitHub* | **`v20.3.2` (12 tools)** | **`8/10`** (`9/11`) | `3` | **`3` (`0`)** | **`1.69s`** | **`17.1s`** | **`12,275`** | **`8,254`** | `71.7k` | **`1,605`** | **`$0.0562`** |
| ↳ *GitHub* | `v20.3.2` (`github` 6) | `8/10` (`10/11`) | `3` | `3` (`0`) | `1.89s` | `17.6s` | `12,309` | `8,119` | `43.5k` | `1,755` | `$0.0544` |
| [Zustand documentation surface](../../../questions/github/Q26.md) ([key](../../../questions/github/answers/Q26.md)) | `gh` CLI | `9.5/10` (`9/9`) | `5` | `4` (`0`) | `4.23s` | `20.1s` | `3,611` | `3,519` | `28.6k` | `1,668` | `$0.0336` |
| ↳ *GitHub* | `v19.1.0` (8 tools) | `2.5/10` (`1/9`) | `6` | `6` (`0`) | `4.37s` | `24.9s` | `5,013` | `4,816` | `196.1k` | `1,467` | `$0.0535` |
| ↳ *GitHub* | **`v20.3.2` (12 tools)** | **`9.5/10`** (`9/9`) | `7` | **`7` (`0`)** | **`2.97s`** | **`24.1s`** | **`3,619`** | **`4,835`** | `167.9k` | **`1,948`** | **`$0.0556`** |
| ↳ *GitHub* | `v20.3.2` (`github` 6) | `9/10` (`8/9`) | `6` | `8` (`0`) | `3.23s` | `21.4s` | `3,099` | `4,706` | `86.6k` | `1,828` | `$0.0457` |
| [React Query public API surface](../../../questions/github/Q27.md) ([key](../../../questions/github/answers/Q27.md)) | `gh` CLI | `8/10` (`7/9`) | `3` | `3` (`0`) | `2.49s` | `19.5s` | `4,456` | `3,608` | `16.9k` | `2,272` | `$0.0388` |
| ↳ *GitHub* | `v19.1.0` (8 tools) | `6.5/10` (`6/9`) | `2` | `2` (`0`) | `1.96s` | `20.0s` | `4,821` | `4,048` | `62.5k` | `1,855` | `$0.0410` |
| ↳ *GitHub* | **`v20.3.2` (12 tools)** | **`8/10`** (`7/9`) | `3` | **`2` (`0`)** | **`1.79s`** | **`15.7s`** | **`4,251`** | **`4,454`** | `69.7k` | **`1,703`** | **`$0.0418`** |
| ↳ *GitHub* | `v20.3.2` (`github` 6) | `9.5/10` (`8/9`) | `3` | `2` (`0`) | `1.76s` | `16.7s` | `4,858` | `4,658` | `41.4k` | `1,983` | `$0.0426` |
| [Hermes agent memory management](../../../questions/github/Q28.md) ([key](../../../questions/github/answers/Q28.md)) | `gh` CLI | `5/10` (`3/12`) | `6` | `6` (`1`) | `4.56s` | `29.2s` | `11,286` | `6,759` | `39.9k` | `2,515` | `$0.0561` |
| ↳ *GitHub* | `v19.1.0` (8 tools) | `7/10` (`9/12`) | `4` | `4` (`0`) | `7.74s` | `34.2s` | `47,724` | `23,432` | `145.3k` | `2,975` | `$0.1380` |
| ↳ *GitHub* | **`v20.3.2` (12 tools)** | **`9/10`** (`11/12`) | `4` | **`5` (`0`)** | **`6.98s`** | **`33.4s`** | **`35,933`** | **`18,336`** | `103.0k` | **`3,205`** | **`$0.1157`** |
| ↳ *GitHub* | `v20.3.2` (`github` 6) | `9/10` (`9/12`) | `4` | `5` (`0`) | `6.52s` | `27.9s` | `24,090` | `13,482` | `64.0k` | `2,740` | `$0.0877` |
| [MCP HTTP transport authorization flow](../../../questions/github/Q29.md) ([key](../../../questions/github/answers/Q29.md)) | `gh` CLI | `9/10` (`11/11`) | `7` | `8` (`1`) | `4.86s` | `32.4s` | `14,413` | `8,836` | `54.8k` | `3,656` | `$0.0774` |
| ↳ *GitHub* | `v19.1.0` (8 tools) | `7/10` (`7/11`) | `3` | `3` (`0`) | `2.92s` | `22.7s` | `17,135` | `9,724` | `95.6k` | `2,345` | `$0.0719` |
| ↳ *GitHub* | **`v20.3.2` (12 tools)** | **`8/10`** (`9/11`) | `3` | **`2` (`0`)** | **`2.52s`** | **`26.9s`** | **`21,072`** | **`11,016`** | `71.4k` | **`2,289`** | **`$0.0741`** |
| ↳ *GitHub* | `v20.3.2` (`github` 6) | `9/10` (`10/11`) | `4` | `3` (`0`) | `3.02s` | `22.9s` | `14,742` | `9,175` | `61.1k` | `2,406` | `$0.0669` |
| [Chromium inter-process communication](../../../questions/github/Q30.md) ([key](../../../questions/github/answers/Q30.md)) | `gh` CLI | `8/10` (`9/11`) | `3` | `2` (`0`) | `3.07s` | `18.0s` | `4,648` | `3,321` | `16.5k` | `1,679` | `$0.0317` |
| ↳ *GitHub* | `v19.1.0` (8 tools) | `6/10` (`7/11`) | `2` | `2` (`0`) | `6.35s` | `29.8s` | `13,363` | `7,423` | `62.5k` | `2,565` | `$0.0616` |
| ↳ *GitHub* | **`v20.3.2` (12 tools)** | **`7.5/10`** (`9/11`) | `3` | **`2` (`0`)** | **`1.23s`** | **`20.2s`** | **`6,081`** | **`4,844`** | `68.8k` | **`1,695`** | **`$0.0432`** |
| ↳ *GitHub* | `v20.3.2` (`github` 6) | `6/10` (`7/11`) | `3` | `3` (`0`) | `1.60s` | `20.7s` | `10,201` | `6,629` | `42.1k` | `2,152` | `$0.0522` |

**Notable 3-way blind-judge findings on GitHub research:**
- **`v20.3.2` (12 tools) achieved `0` wrong atomic facts across all 30 questions (`242` right, `38` missing, `0` wrong, `2` unsupported)** — outscoring `gh` CLI on verified right facts (`242` vs `234`) and beating `v19.1.0` by **`+22` right facts** (`242` vs `220`) and **`+0.78` blind quality points** (`8.73` vs `7.95`, `6` swap-confirmed wins and `0` losses).
- **Where `v20.3.2` (12 tools) won decisively in 3-way blind grading:**
  - [Hermes agent memory management](../../../questions/github/Q28.md): **`9/10` (`10/12` facts)** vs `v19.1.0` `7/10` (`7/12`) and `gh` CLI `5/10` (`5/12`, failed shell call).
  - [Vitest's dependency on Vite](../../../questions/github/Q14.md): **`9/10` (`6/7` facts)** vs `v19.1.0` `2/10` (`2/7`) and `gh` CLI `8.5/10` (`5/7`).
  - [Zustand documentation surface](../../../questions/github/Q26.md): **`9.5/10` (`9/9` facts)** vs `v19.1.0` `2.5/10` (`2/9`), tying `gh` CLI (`9.5/10`).
  - [Axios release-range compare](../../../questions/github/Q22.md): **`10/10` (`9/9` facts)** vs `gh` CLI `9/10` (`7/9`) and `v19.1.0` `7/10` (`6/9`) — `v20.3.2`'s compact commit-line grammar returned all 61 commits in one reply instead of truncating at 30.
  - [Express router cross-repository trace](../../../questions/github/Q6.md): **`9.5/10` (`7/7` facts)** vs `v19.1.0` `9/10` (`6/7`) and `gh` CLI `7.5/10` (`6/7`).

---

## 6. Multi-tool workflow ledger (all 8 workflows: 4 GitHub + 4 Local)

### GitHub multi-tool workflows (simultaneous 3-way blind + `github` 6-tool preset)

| Workflow & Rubric | Arm | Blind Score | Turns | Calls (Fail) | Tool Time | Wall Time | Reply Chars | New In Tok | Cache-Read | Out Tok | Cost |
|---|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| [Click 8.1.7 to 8.1.8](../../../questions/workflows/W2.md) ([key](../../../questions/workflows/answers/W2.md)) | `gh` CLI | `10/10` | `4` | `3` (`0`) | `3.74s` | `23.1s` | `14,153` | `7,544` | `26.7k` | `1,906` | `$0.0519` |
| ↳ *GitHub workflow* | `v19.1.0` (8 tools) | `6/10` | `9` | `8` (`0`) | `3.81s` | `43.0s` | `89,205` | `47,230` | `430.7k` | `3,981` | `$0.2718` |
| ↳ *GitHub workflow* | **`v20.3.2` (12 tools)** | **`9/10`** | `5` | **`4` (`1`)** | **`1.65s`** | **`19.8s`** | **`17,147`** | **`10,800`** | `117.4k` | **`1,927`** | **`$0.0742`** |
| ↳ *GitHub workflow* | `v20.3.2` (`github` 6) | `9/10` | `4` | `3` (`0`) | `2.22s` | `18.2s` | `17,178` | `10,484` | `60.1k` | `1,686` | `$0.0648` |
| [Vite's server.warmup option](../../../questions/workflows/W3.md) ([key](../../../questions/workflows/answers/W3.md)) | `gh` CLI | `9/10` | `4` | `3` (`1`) | `8.32s` | `20.5s` | `1,214` | `2,329` | `21.4k` | `1,118` | `$0.0226` |
| ↳ *GitHub workflow* | `v19.1.0` (8 tools) | `8/10` | `4` | `4` (`0`) | `4.95s` | `20.3s` | `4,331` | `4,357` | `128.5k` | `1,432` | `$0.0446` |
| ↳ *GitHub workflow* | **`v20.3.2` (12 tools)** | **`8/10`** | `5` | **`8` (`1`)** | **`4.48s`** | **`21.5s`** | **`5,800`** | **`6,756`** | `119.5k` | **`1,930`** | **`$0.0583`** |
| ↳ *GitHub workflow* | `v20.3.2` (`github` 6) | `8/10` | `4` | `4` (`0`) | `3.67s` | `19.2s` | `4,001` | `5,368` | `56.6k` | `1,611` | `$0.0432` |
| [Pallets repositories and their Python floor](../../../questions/workflows/W4.md) ([key](../../../questions/workflows/answers/W4.md)) | `gh` CLI | `10/10` | `6` | `9` (`3`) | `5.87s` | `21.4s` | `635` | `2,908` | `33.2k` | `1,878` | `$0.0337` |
| ↳ *GitHub workflow* | `v19.1.0` (8 tools) | `10/10` | `3` | `3` (`0`) | `4.12s` | `16.7s` | `9,349` | `6,472` | `95.4k` | `1,234` | `$0.0478` |
| ↳ *GitHub workflow* | **`v20.3.2` (12 tools)** | **`10/10`** | `4` | **`3` (`0`)** | **`1.73s`** | **`16.0s`** | **`1,462`** | **`3,630`** | `92.6k` | **`1,362`** | **`$0.0374`** |
| ↳ *GitHub workflow* | `v20.3.2` (`github` 6) | `10/10` | `3` | `3` (`0`) | `2.23s` | `14.5s` | `1,714` | `3,389` | `40.0k` | `1,139` | `$0.0289` |
| [Go http.Server.Shutdown](../../../questions/workflows/W5.md) ([key](../../../questions/workflows/answers/W5.md)) | `gh` CLI | `9/10` | `3` | `2` (`0`) | `1.77s` | `15.2s` | `5,492` | `3,901` | `15.4k` | `1,433` | `$0.0315` |
| ↳ *GitHub workflow* | `v19.1.0` (8 tools) | `10/10` | `3` | `3` (`0`) | `2.21s` | `24.3s` | `12,561` | `8,012` | `96.5k` | `2,966` | `$0.0714` |
| ↳ *GitHub workflow* | **`v20.3.2` (12 tools)** | **`10/10`** | `2` | **`1` (`0`)** | **`1.23s`** | **`13.1s`** | **`4,984`** | **`4,618`** | `44.6k` | **`1,261`** | **`$0.0355`** |
| ↳ *GitHub workflow* | `v20.3.2` (`github` 6) | `10/10` | `2` | `1` (`0`) | `1.42s` | `11.9s` | `4,984` | `4,466` | `25.8k` | `1,195` | `$0.0324` |

### Local multi-tool workflows (`v20.3.2` 12 tools vs `v19.1.0` 8 tools: `lspSearch` + `astSearch` + `structureSearch` + `localSearch` + `localFetch`)

| Workflow & Rubric | Arm | Blind Score | Turns | Calls (Fail) | Tool Time | Wall Time | Reply Chars | New In Tok | Cache-Read | Out Tok | Cost |
|---|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| [Callers of Head.Appender](../../../questions/workflows/W7.md) ([key](../../../questions/workflows/answers/W7.md)) | `v19.1.0` (8 tools) | `9/10` | `6` | `6` (`2`) | `18.78s` | `50.5s` | `29,091` | `16,668` | `209.3k` | `3,184` | `$0.1194` |
| ↳ *local workflow* | **`v20.3.2` (12 tools)** | **`10/10`** | `7` | **`8` (`0`)** | **`22.48s`** | **`59.9s`** | **`21,474`** | **`15,118`** | `197.0k` | **`4,214`** | **`$0.1223`** |
| [Django's largest modules](../../../questions/workflows/W8.md) ([key](../../../questions/workflows/answers/W8.md)) | `v19.1.0` (8 tools) | `10/10` | `5` | `5` (`2`) | `3.70s` | `22.1s` | `10,589` | `7,592` | `168.7k` | `2,041` | `$0.0676` |
| ↳ *local workflow* | **`v20.3.2` (12 tools)** | **`10/10`** | `3` | **`2` (`0`)** | **`0.30s`** | **`14.7s`** | **`2,929`** | **`3,862`** | `68.7k` | **`1,662`** | **`$0.0389`** |
| [Unsafe code in Tokio's AsyncRead impls](../../../questions/workflows/W9.md) ([key](../../../questions/workflows/answers/W9.md)) | `v19.1.0` (8 tools) | `8/10` | `6` | `9` (`2`) | `3.28s` | `47.4s` | `57,167` | `33,491` | `258.3k` | `6,311` | `$0.2229` |
| ↳ *local workflow* | **`v20.3.2` (12 tools)** | **`10/10`** | `5` | **`5` (`1`)** | **`1.04s`** | **`20.7s`** | **`10,607`** | **`8,849`** | `126.2k` | **`2,480`** | **`$0.0728`** |
| [Excalidraw's delete action](../../../questions/workflows/W10.md) ([key](../../../questions/workflows/answers/W10.md)) | `v19.1.0` (8 tools) | `9/10` | `7` | `9` (`2`) | `1.52s` | `30.1s` | `49,691` | `26,150` | `297.4k` | `3,844` | `$0.1727` |
| ↳ *local workflow* | **`v20.3.2` (12 tools)** | **`10/10`** | `8` | **`7` (`1`)** | **`0.31s`** | **`28.4s`** | **`28,318`** | **`15,824`** | `231.8k` | **`3,270`** | **`$0.1191`** |

---

## 7. Full per-question ledger — Local code on disk (all 30 `local-core` questions)

Every question ran against the 15 pinned open-source clones ([local/README.md](../../../local/README.md)). `v20.3.2` (12 tools) scored **`9.97 / 10`** (`29` perfect `10/10` scores and one `9/10`), incurred **`0` wrong facts**, and cost **less than `v19.1.0` on all `30 / 30` questions (`0.55x` geometric mean)**.

| Question & Rubric | Arm | Blind Score (Facts) | Turns | Calls (Fail) | Tool Time | Wall Time | Reply Chars | New In Tok | Cache-Read | Out Tok | Cost |
|---|---|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| [Tokio's free spawn_blocking function](../../../questions/local-core/Q1.md) ([key](../../../questions/local-core/answers/Q1.md)) | `v19.1.0` (8 tools) | `10/10` (`3/3`) | `4` | `4` (`1`) | `0.33s` | `16.1s` | `6,888` | `5,521` | `132.5k` | `1,397` | `$0.0493` |
| ↳ *local* | **`v20.3.2` (12 tools)** | **`9/10`** (`3/3`) | **`3`** | **`2` (`0`)** | **`0.12s`** | **`10.8s`** | **`2,003`** | **`3,366`** | **`68.8k`** | **`707`** | **`$0.0274`** |
| [Lodash chunk body](../../../questions/local-core/Q2.md) ([key](../../../questions/local-core/answers/Q2.md)) | `v19.1.0` (8 tools) | `10/10` (`5/5`) | `3` | `3` (`0`) | `2.35s` | `23.2s` | `3,754` | `3,656` | `95.1k` | `1,194` | `$0.0361` |
| ↳ *local* | **`v20.3.2` (12 tools)** | **`10/10`** (`5/5`) | **`3`** | **`2` (`0`)** | **`0.17s`** | **`12.6s`** | **`1,598`** | **`3,052`** | **`68.4k`** | **`828`** | **`$0.0273`** |
| [Prometheus chunk encoding directory](../../../questions/local-core/Q3.md) ([key](../../../questions/local-core/answers/Q3.md)) | `v19.1.0` (8 tools) | `10/10` | `4` | `3` (`1`) | `1.00s` | `16.4s` | `2,828` | `3,348` | `128.8k` | `1,202` | `$0.0383` |
| ↳ *local* | **`v20.3.2` (12 tools)** | **`10/10`** | **`2`** | **`2` (`0`)** | **`0.09s`** | **`7.6s`** | **`1,060`** | **`2,896`** | **`44.6k`** | **`859`** | **`$0.0246`** |
| [Redis listpack encoding constant](../../../questions/local-core/Q4.md) ([key](../../../questions/local-core/answers/Q4.md)) | `v19.1.0` (8 tools) | `10/10` (`2/2`) | `4` | `4` (`2`) | `0.39s` | `19.6s` | `3,642` | `3,999` | `129.2k` | `1,034` | `$0.0392` |
| ↳ *local* | **`v20.3.2` (12 tools)** | **`10/10`** (`2/2`) | **`3`** | **`2` (`0`)** | **`0.23s`** | **`14.7s`** | **`1,599`** | **`3,168`** | **`68.4k`** | **`656`** | **`$0.0261`** |
| [Cats Functor type class](../../../questions/local-core/Q5.md) ([key](../../../questions/local-core/answers/Q5.md)) | `v19.1.0` (8 tools) | `5/10` (`2/4`) | `4` | `4` (`1`) | `2.73s` | `19.4s` | `4,508` | `4,422` | `129.8k` | `1,278` | `$0.0434` |
| ↳ *local* | **`v20.3.2` (12 tools)** | **`10/10`** (`4/4`) | **`4`** | **`4` (`0`)** | **`0.18s`** | **`15.0s`** | **`2,030`** | **`3,721`** | **`92.5k`** | **`992`** | **`$0.0340`** |
| [Django get_random_string](../../../questions/local-core/Q6.md) ([key](../../../questions/local-core/answers/Q6.md)) | `v19.1.0` (8 tools) | `10/10` (`3/3`) | `4` | `4` (`2`) | `0.56s` | `12.3s` | `5,021` | `4,517` | `130.7k` | `1,017` | `$0.0413` |
| ↳ *local* | **`v20.3.2` (12 tools)** | **`10/10`** (`3/3`) | **`3`** | **`2` (`0`)** | **`0.43s`** | **`9.7s`** | **`3,970`** | **`4,078`** | **`68.4k`** | **`658`** | **`$0.0297`** |
| [Excalidraw isTextBindableContainer call sites](../../../questions/local-core/Q7.md) ([key](../../../questions/local-core/answers/Q7.md)) | `v19.1.0` (8 tools) | `10/10` | `4` | `4` (`2`) | `1.18s` | `20.7s` | `11,620` | `8,083` | `129.6k` | `2,276` | `$0.0680` |
| ↳ *local* | **`v20.3.2` (12 tools)** | **`10/10`** | **`2`** | **`1` (`0`)** | **`0.18s`** | **`9.1s`** | **`1,586`** | **`2,937`** | **`44.6k`** | **`983`** | **`$0.0260`** |
| [Prometheus NewRangeQuery callers](../../../questions/local-core/Q8.md) ([key](../../../questions/local-core/answers/Q8.md)) | `v19.1.0` (8 tools) | `6/10` (`2/2`) | `7` | `7` (`3`) | `3.52s` | `41.1s` | `24,047` | `15,389` | `259.0k` | `3,809` | `$0.1255` |
| ↳ *local* | **`v20.3.2` (12 tools)** | **`10/10`** (`2/2`) | **`2`** | **`1` (`0`)** | **`0.14s`** | **`12.5s`** | **`1,493`** | **`2,912`** | **`44.6k`** | **`957`** | **`$0.0257`** |
| [Tokio fs functions that skip asyncify](../../../questions/local-core/Q9.md) ([key](../../../questions/local-core/answers/Q9.md)) | `v19.1.0` (8 tools) | `9/10` | `5` | `6` (`3`) | `0.92s` | `28.0s` | `28,834` | `16,648` | `189.1k` | `3,067` | `$0.1161` |
| ↳ *local* | **`v20.3.2` (12 tools)** | **`10/10`** | **`6`** | **`6` (`0`)** | **`0.30s`** | **`29.8s`** | **`20,931`** | **`13,844`** | **`158.4k`** | **`3,013`** | **`$0.1013`** |
| [Django SuspiciousOperation subclasses](../../../questions/local-core/Q10.md) ([key](../../../questions/local-core/answers/Q10.md)) | `v19.1.0` (8 tools) | `10/10` | `4` | `4` (`3`) | `0.41s` | `17.7s` | `4,643` | `4,432` | `130.6k` | `1,624` | `$0.0470` |
| ↳ *local* | **`v20.3.2` (12 tools)** | **`10/10`** | **`2`** | **`2` (`0`)** | **`0.47s`** | **`11.8s`** | **`6,133`** | **`5,208`** | **`44.6k`** | **`1,255`** | **`$0.0378`** |
| [Django query.py outline](../../../questions/local-core/Q11.md) ([key](../../../questions/local-core/answers/Q11.md)) | `v19.1.0` (8 tools) | `10/10` | `3` | `3` (`1`) | `0.39s` | `13.7s` | `20,207` | `10,929` | `103.3k` | `1,731` | `$0.0713` |
| ↳ *local* | **`v20.3.2` (12 tools)** | **`10/10`** | **`3`** | **`2` (`0`)** | **`0.13s`** | **`12.0s`** | **`3,869`** | **`4,017`** | **`68.8k`** | **`1,259`** | **`$0.0355`** |
| [Excalidraw package dependency sections](../../../questions/local-core/Q12.md) ([key](../../../questions/local-core/answers/Q12.md)) | `v19.1.0` (8 tools) | `10/10` | `5` | `7` (`2`) | `1.01s` | `19.4s` | `14,017` | `10,476` | `175.1k` | `2,185` | `$0.0812` |
| ↳ *local* | **`v20.3.2` (12 tools)** | **`10/10`** | **`2`** | **`5` (`0`)** | **`0.07s`** | **`9.0s`** | **`2,333`** | **`4,067`** | **`44.6k`** | **`1,119`** | **`$0.0319`** |
| [Tokio backtrace dependency](../../../questions/local-core/Q13.md) ([key](../../../questions/local-core/answers/Q13.md)) | `v19.1.0` (8 tools) | `10/10` (`3/3`) | `3` | `4` (`0`) | `2.51s` | `16.5s` | `10,476` | `7,155` | `98.0k` | `1,153` | `$0.0499` |
| ↳ *local* | **`v20.3.2` (12 tools)** | **`10/10`** (`3/3`) | **`2`** | **`2` (`0`)** | **`0.07s`** | **`7.0s`** | **`4,584`** | **`4,831`** | **`44.6k`** | **`732`** | **`$0.0311`** |
| [Guava ForwardingCollection subclasses](../../../questions/local-core/Q14.md) ([key](../../../questions/local-core/answers/Q14.md)) | `v19.1.0` (8 tools) | `10/10` | `4` | `4` (`3`) | `0.51s` | `17.8s` | `8,423` | `6,521` | `132.3k` | `1,906` | `$0.0584` |
| ↳ *local* | **`v20.3.2` (12 tools)** | **`10/10`** | **`3`** | **`2` (`0`)** | **`0.16s`** | **`11.6s`** | **`2,580`** | **`3,626`** | **`69.0k`** | **`1,204`** | **`$0.0334`** |
| [Redis setGenericCommand callers](../../../questions/local-core/Q15.md) ([key](../../../questions/local-core/answers/Q15.md)) | `v19.1.0` (8 tools) | `10/10` | `4` | `5` (`1`) | `4.12s` | `19.8s` | `9,635` | `7,221` | `132.5k` | `1,823` | `$0.0603` |
| ↳ *local* | **`v20.3.2` (12 tools)** | **`10/10`** | **`2`** | **`1` (`0`)** | **`0.23s`** | **`9.6s`** | **`1,860`** | **`3,106`** | **`44.6k`** | **`819`** | **`$0.0251`** |
| [Newtonsoft license headers behind a BOM](../../../questions/local-core/Q16.md) ([key](../../../questions/local-core/answers/Q16.md)) | `v19.1.0` (8 tools) | `8/10` (`3/4`) | `6` | `6` (`2`) | `1.24s` | `22.3s` | `10,986` | `8,206` | `209.4k` | `2,367` | `$0.0774` |
| ↳ *local* | **`v20.3.2` (12 tools)** | **`10/10`** (`4/4`) | **`3`** | **`4` (`0`)** | **`0.13s`** | **`12.4s`** | **`4,127`** | **`5,163`** | **`69.4k`** | **`1,450`** | **`$0.0421`** |
| [Checker declarations in an 8 MB fixture](../../../questions/local-core/Q17.md) ([key](../../../questions/local-core/answers/Q17.md)) | `v19.1.0` (8 tools) | `10/10` (`4/4`) | `3` | `4` (`1`) | `11.58s` | `22.9s` | `4,370` | `4,545` | `96.5k` | `1,309` | `$0.0409` |
| ↳ *local* | **`v20.3.2` (12 tools)** | **`10/10`** (`4/4`) | **`2`** | **`2` (`1`)** | **`0.33s`** | **`7.3s`** | **`1,307`** | **`3,184`** | **`44.6k`** | **`696`** | **`$0.0242`** |
| [LangChain v1 langgraph pin and lock](../../../questions/local-core/Q18.md) ([key](../../../questions/local-core/answers/Q18.md)) | `v19.1.0` (8 tools) | `4/10` (`0/3`) | `4` | `4` (`1`) | `1.99s` | `15.1s` | `6,548` | `5,473` | `131.8k` | `1,385` | `$0.0489` |
| ↳ *local* | **`v20.3.2` (12 tools)** | **`10/10`** (`2/3`) | **`2`** | **`2` (`0`)** | **`0.11s`** | **`7.4s`** | **`810`** | **`2,977`** | **`44.7k`** | **`670`** | **`$0.0231`** |
| [TypeScript assignability diagnostic codes](../../../questions/local-core/Q19.md) ([key](../../../questions/local-core/answers/Q19.md)) | `v19.1.0` (8 tools) | `10/10` | `7` | `7` (`3`) | `5.47s` | `30.5s` | `9,778` | `8,141` | `240.7k` | `2,949` | `$0.0861` |
| ↳ *local* | **`v20.3.2` (12 tools)** | **`10/10`** | **`2`** | **`2` (`0`)** | **`0.29s`** | **`8.4s`** | **`3,894`** | **`4,285`** | **`44.7k`** | **`1,010`** | **`$0.0317`** |
| [Histogram in Rust versus Go](../../../questions/local-core/Q20.md) ([key](../../../questions/local-core/answers/Q20.md)) | `v19.1.0` (8 tools) | `10/10` | `4` | `3` (`1`) | `0.95s` | `15.7s` | `7,704` | `6,043` | `130.9k` | `1,570` | `$0.0529` |
| ↳ *local* | **`v20.3.2` (12 tools)** | **`10/10`** | **`3`** | **`3` (`0`)** | **`0.39s`** | **`11.0s`** | **`3,542`** | **`4,242`** | **`69.7k`** | **`1,089`** | **`$0.0348`** |
| [Django non-ASCII static file](../../../questions/local-core/Q21.md) ([key](../../../questions/local-core/answers/Q21.md)) | `v19.1.0` (8 tools) | `10/10` (`3/3`) | `3` | `3` (`1`) | `0.56s` | `13.0s` | `15,674` | `9,886` | `99.5k` | `1,400` | `$0.0635` |
| ↳ *local* | **`v20.3.2` (12 tools)** | **`10/10`** (`3/3`) | **`4`** | **`5` (`0`)** | **`0.24s`** | **`12.7s`** | **`4,779`** | **`5,448`** | **`95.7k`** | **`1,333`** | **`$0.0447`** |
| [pkg/errors in Prometheus](../../../questions/local-core/Q22.md) ([key](../../../questions/local-core/answers/Q22.md)) | `v19.1.0` (8 tools) | `10/10` (`4/4`) | `4` | `5` (`2`) | `0.76s` | `19.7s` | `12,306` | `9,826` | `137.3k` | `2,446` | `$0.0775` |
| ↳ *local* | **`v20.3.2` (12 tools)** | **`10/10`** (`4/4`) | **`2`** | **`2` (`0`)** | **`0.33s`** | **`11.9s`** | **`2,150`** | **`3,630`** | **`44.6k`** | **`1,370`** | **`$0.0327`** |
| [Prometheus target relabeling function](../../../questions/local-core/Q23.md) ([key](../../../questions/local-core/answers/Q23.md)) | `v19.1.0` (8 tools) | `10/10` (`3/3`) | `5` | `5` (`2`) | `0.58s` | `18.8s` | `14,854` | `10,194` | `172.6k` | `2,179` | `$0.0798` |
| ↳ *local* | **`v20.3.2` (12 tools)** | **`10/10`** (`3/3`) | **`3`** | **`3` (`0`)** | **`0.27s`** | **`10.5s`** | **`3,477`** | **`4,236`** | **`69.4k`** | **`1,021`** | **`$0.0341`** |
| [TypeScript compiler pins across three repos](../../../questions/local-core/Q24.md) ([key](../../../questions/local-core/answers/Q24.md)) | `v19.1.0` (8 tools) | `10/10` | `6` | `8` (`4`) | `1.09s` | `35.2s` | `20,765` | `14,876` | `220.0k` | `4,449` | `$0.1260` |
| ↳ *local* | **`v20.3.2` (12 tools)** | **`10/10`** | **`2`** | **`1` (`0`)** | **`0.09s`** | **`11.1s`** | **`3,148`** | **`3,958`** | **`44.7k`** | **`1,150`** | **`$0.0318`** |
| [Kubelet eviction decisions](../../../questions/local-core/Q25.md) ([key](../../../questions/local-core/answers/Q25.md)) | `v19.1.0` (8 tools) | `10/10` | `4` | `4` (`1`) | `3.04s` | `17.0s` | `10,520` | `7,526` | `134.6k` | `1,580` | `$0.0593` |
| ↳ *local* | **`v20.3.2` (12 tools)** | **`10/10`** | **`4`** | **`3` (`0`)** | **`0.14s`** | **`15.1s`** | **`7,065`** | **`6,204`** | **`94.2k`** | **`1,339`** | **`$0.0476`** |
| [Sorted-set add option conflicts](../../../questions/local-core/Q26.md) ([key](../../../questions/local-core/answers/Q26.md)) | `v19.1.0` (8 tools) | `10/10` | `4` | `4` (`2`) | `1.46s` | `14.7s` | `7,167` | `5,389` | `131.0k` | `1,268` | `$0.0473` |
| ↳ *local* | **`v20.3.2` (12 tools)** | **`10/10`** | **`3`** | **`2` (`0`)** | **`0.25s`** | **`9.4s`** | **`3,705`** | **`4,111`** | **`68.7k`** | **`830`** | **`$0.0316`** |
| [Tokio work-stealing search](../../../questions/local-core/Q27.md) ([key](../../../questions/local-core/answers/Q27.md)) | `v19.1.0` (8 tools) | `10/10` | `4` | `4` (`1`) | `0.48s` | `20.0s` | `24,361` | `12,540` | `138.9k` | `2,369` | `$0.0877` |
| ↳ *local* | **`v20.3.2` (12 tools)** | **`10/10`** | **`3`** | **`2` (`0`)** | **`0.26s`** | **`14.0s`** | **`7,135`** | **`5,355`** | **`69.5k`** | **`1,531`** | **`$0.0437`** |
| [Django CSRF checks on HTTPS](../../../questions/local-core/Q28.md) ([key](../../../questions/local-core/answers/Q28.md)) | `v19.1.0` (8 tools) | `10/10` | `3` | `3` (`0`) | `1.09s` | `14.6s` | `10,865` | `6,366` | `95.4k` | `1,444` | `$0.0494` |
| ↳ *local* | **`v20.3.2` (12 tools)** | **`10/10`** | **`3`** | **`3` (`0`)** | **`0.12s`** | **`13.3s`** | **`8,759`** | **`6,086`** | **`69.0k`** | **`1,431`** | **`$0.0455`** |
| [Guava cache weight eviction](../../../questions/local-core/Q29.md) ([key](../../../questions/local-core/answers/Q29.md)) | `v19.1.0` (8 tools) | `10/10` | `3` | `3` (`0`) | `2.90s` | `17.5s` | `9,432` | `6,353` | `96.6k` | `1,797` | `$0.0530` |
| ↳ *local* | **`v20.3.2` (12 tools)** | **`10/10`** | **`3`** | **`2` (`0`)** | **`0.12s`** | **`13.2s`** | **`4,140`** | **`4,373`** | **`69.1k`** | **`1,393`** | **`$0.0383`** |
| [JSON lexer surrogate pairs](../../../questions/local-core/Q30.md) ([key](../../../questions/local-core/answers/Q30.md)) | `v19.1.0` (8 tools) | `10/10` | `5` | `6` (`2`) | `0.91s` | `19.7s` | `12,020` | `7,099` | `169.2k` | `1,897` | `$0.0643` |
| ↳ *local* | **`v20.3.2` (12 tools)** | **`10/10`** | **`3`** | **`2` (`0`)** | **`0.06s`** | **`12.6s`** | **`5,865`** | **`4,460`** | **`69.0k`** | **`1,116`** | **`$0.0359`** |

---

## 8. End-to-end tool, surface & security quality receipt (`dev e2e --tier all`)

Alongside the 306 blind-judged agent sessions, published `@octocodeai/octocode-mcp@20.3.2` (`20.3.2+705cdbab`) passed **`36 / 36` deterministic end-to-end cases (`426 / 426` checks, `0` failed)** across CLI and persistent stdio MCP against live external oracles (`gh api`, npm, OSV, `api.deps.dev`, and ground-truth fixtures). Full per-tool breakdown: **[SCORECARD.md](SCORECARD.md)** and **[CHECKS.md](../../../CHECKS.md)**.

| Quality Gate | Scope Verified | Result |
|---|---|---|
| **Local & semantic tools (`7` tools)** | `localSearch` (BM25 + text + counts), `localFetch` (`matchString + block`, multi-page reconstruction), `structureSearch`, `astSearch` (13 parsers), `lspSearch` (`tsgo` + `rust-analyzer`), `graphBuild`, `graphQuery` | **`16 / 16` cases · `117 / 117` checks · `0` failed** |
| **GitHub, package & classification tools (`10` tools)** | `ghSearchRepo`, `ghStructure`, `ghGetFileContent`, `ghSearchCode`, `ghSearchHistory` (`workflowRun`/alerts/`diff`), `ghGetHistoryItem` (`next.log`), `artifactSearch`, `securityCheck` (OSV + Scorecard), `ghCloneRepo`, `clasify` preflight | **`17 / 17` cases · `89 / 89` checks · `0` failed** |
| **MCP surface, presets & contract resources** | `default` (`7`), `local` (`5`), `github` (`6`), `full` (`14`/`15`), `TOOLS_TO_RUN`, `DISABLE_TOOLS`, `octocode://contract/output/<tool>` (`18` resources), `0` disabled-tool leaks in `instructions` | **`2 / 2` cases · `30 / 30` checks · `0` failed** |
| **Security redaction & path policy** | Value-only `[REDACTED-…]` secret masking, streaming cursor-boundary redaction, unconditional `.env` / key-file withholding locally & on GitHub, symlink and `ALLOWED_PATHS` enforcement | **`1 / 1` case · `190 / 190` checks · `0` failed** |
| **Bundled Agent Skills (`20` public + `7` dev)** | Schema, frontmatter triggers, standalone references, and plugin staging checks (`dev skills:check`) | **`27 / 27` skills `OK` · `0` errors · `0` warnings** |
| **Total** | **100% CLI = MCP parity across all 17 tools** | **`36 / 36` cases · `426 / 426` checks · `0` failed** |

---

## 9. How to reproduce this benchmark

```bash
# 1. Install published releases in an isolated directory outside this repository
mkdir -p ~/octocode-bench-20261208/v20 ~/octocode-bench-20261208/v19
npm install --prefix ~/octocode-bench-20261208/v20 @octocodeai/octocode-mcp@20.3.2
npm install --prefix ~/octocode-bench-20261208/v19 octocode-mcp@19.1.0

# 2. Clone the 15 pinned local repositories per packages/octocode-benchmark/local/README.md
#    into ~/octocode-bench-20261208/clones

# 3. Run each round strictly one-by-one (jobs: 1, warmup: true), judge blind in both orders, and analyze
DEV=skills-dev/octocode-dev/scripts/dev.mjs
for ROUND in \
  packages/octocode-benchmark/harness/rounds/20.3.2-2026-12-08-gh.json \
  packages/octocode-benchmark/harness/rounds/20.3.2-2026-12-08-v19.json \
  packages/octocode-benchmark/harness/rounds/20.3.2-2026-12-08-three-way.json; do
  caffeinate -i node "$DEV" bench run "$ROUND"
  caffeinate -i node "$DEV" bench judge "$ROUND" first
  caffeinate -i node "$DEV" bench judge "$ROUND" swap
  node "$DEV" bench analyze "$ROUND"
done
```
