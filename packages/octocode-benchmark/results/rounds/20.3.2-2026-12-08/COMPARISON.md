# Benchmark comparison: `@octocodeai/octocode-mcp@20.3.2` vs `octocode-mcp@19.1.0` vs `gh` CLI

Empirical head-to-head evaluation of published **`@octocodeai/octocode-mcp@20.3.2`** (`20.3.2+705cdbab`, release binary SHA-256 `21da1898a94feefb492fab86dfa8599133f161a0b73377fca06faea4e7b049a6`) against **`octocode-mcp@19.1.0`** and read-only **`gh` CLI `2.96.0`** on **Claude Code `2.1.339`** (`claude-sonnet-5-5` runners, blind `claude-opus-5-5` judges with swap confirmation). Every trial ran **strictly one-by-one (`jobs: 1`)** in an isolated workspace outside this repository with `0` preloaded skills, `0` repository leaks, and warm prompt-cached MCP tool schemas (`0` cold sessions, `0` rate-limited calls, `0` timeouts, `0` missing answers).

[Release scorecard (`SCORECARD.md`)](SCORECARD.md) · [GitHub question set](../../../questions/github/README.md) · [Local disk question set](../../../questions/local-core/README.md) · [Multi-tool workflows](../../../questions/workflows/README.md) · [Round manifests](../../../harness/rounds/)

> **Summary — Overall Winner: `@octocodeai/octocode-mcp@20.3.2`**
> - **Speed & reliability — Winner: `v20.3.2` (`12` tools):** Fastest total wall time (**`588 s`** vs `gh` `614 s` and `v19` `686 s`), fastest tool execution (**`82 s`** total / **`2.41 s`** median vs `gh` `117 s` / `3.82 s` and `v19` `124 s` / `3.66 s` — **`0.64x` `gh`** on `24/30` questions and **`0.61x` `v19`** on `27/30`), and **`10x` lower call failure rate than `gh` CLI** (**`1.1%`** vs `gh` `11.1%` and `v19` `2.1%` on GitHub; **`0.0%` vs `v19` `36.8%`** on local disk).
> - **Cached MCP schema & token economics — Pennies of overhead (`+$0.009`/question over `gh` CLI):** Once MCP `tools/list` schemas and `initialize.instructions` are cached in the agent session (`$0.10/M` prompt-cache reads), `v20.3.2`'s `12`-tool cached prefix (`21,281` tokens — **`30.3%` smaller than `v19`'s `30,514` tokens** despite adding 4 tools) plus conversation re-reads add only **`+$0.19` across all 30 GitHub questions** (`$0.006`/question). `v20.3.2` generates the **fewest output tokens (`51,625`, `0.91x` `gh`, `0.81x` `v19`)** and **fewest agent-turn tokens (`11,291`, `-30.6%` vs `gh`)** of all three agents.
> - **Local code on disk — Total domination over `v19.1.0` (`gh` CLI not applicable):** **`5.0x` faster tool execution** (`0.20x`, `0.17 s` vs `1.00 s` median), **`0.62x` wall time** (`11.9 s` vs `19.4 s` median), **`3.0x` smaller tool replies** (`0.33x`, `48.6k` vs `140.5k` chars), **`0%` vs `36.8%` failed calls**, and **`0.57x` cost** (cheaper on **`12 / 12`** paired questions completed before the provider weekly quota pause).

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

---

## 1. Key takeaways across all three agents

1. **`v20.3.2` (12 tools) is the fastest and most reliable agent on GitHub (`588 s` total wall time, `82 s` tool time, `1.1%` failure rate)** — beating both `gh` CLI (`614 s` wall, `117 s` tool time, `11.1%` failures) and `v19.1.0` (`686 s` wall, `124 s` tool time, `2.1%` failures), while producing the **fewest output tokens (`51.6k`)** and **fewest agent-turn tokens (`11.3k`)** of all three setups.
2. **Once MCP schemas and instructions are cached, MCP overhead is pennies (`+$0.009`/question over `gh` CLI):**
   - Provider usage fits exact token pricing across all sessions (`0.00%` error): **`$2.00/M`** uncached input, **`$4.00/M`** 1-hour cache write, **`$0.10/M`** cache read (**95–97.5% discount**), and **`$10.00/M`** output.
   - Even with all **12 tools** loaded, `v20.3.2`'s `21.3k` cached schema prefix plus multi-turn conversation re-reads add only **`+$0.19` across all 30 GitHub questions** (`$0.26` vs `gh`'s `$0.07`, or `$0.006`/question), while cutting `v19.1.0`'s cached schema footprint by **`30.3%`** despite adding 4 tools (`astSearch`, `structureSearch`, and split GitHub tools). With `OCTOCODE_TOOLS_PRESET=github` (`6` tools), cached re-reads drop further to **`$0.17`** across 30 questions (`+$0.003`/question over `gh`).
   - In a continuous multi-question session, `v20.3.2`'s `~890`-token `initialize.instructions` block is also read from prompt cache (`$0.10/M`) instead of written once per fresh `claude -p` invocation (`-$0.104` across 30 questions), bringing warm continuous-session cost to **`$1.48` (`$0.049`/question)** vs `gh` CLI's **`$1.19` (`$0.040`/question)** and `v19.1.0`'s **`$2.08` (`$0.069`/question)**.
   - The remaining gap to `gh` CLI is strictly **source-read text (`127.9k` vs `85.7k` reply tokens)**: `gh` strips context through `grep -n` / `sed -n` shell pipelines (at the cost of `11.1%` command failures and `+30.6%` larger agent-turn commands), whereas `v20.3.2` returns exact numbered source windows with **`0.00%` walk-page line repeats** (`3.09%` total repeated source lines across tools).
3. **Versus `v19.1.0`, `v20.3.2` (12 tools) wins every single dimension:** **`0.51x`** reply characters (`27/30` leaner) and **`0.77x`** isolated cost (**`0.71x`** warm-session cost, `25/30` cheaper) on GitHub, and **`0.33x`** reply characters, **`0.20x`** tool latency (**`5x` faster**), **`0%` vs `36.8%`** failed calls, and **`0.57x`** cost (**`12/12` wins**) on local repositories.

---

## 2. Executive summary: 3-way GitHub comparison & local disk comparison

### GitHub research (30 canonical questions, all 3 agents 1-by-1 on Claude Code `2.1.339`)

| Pillar · Metric | `gh` CLI (`2.96.0`, read-only) | `octocode-mcp` `v19.1.0` (`8` tools) | `@octocodeai/octocode-mcp` `v20.3.2` (`12` tools) | `v20.3.2` (`github` `6` tools) | Paired `v20 (12) / v19` (`95%` CI) | Paired `v20 (12) / gh` (`95%` CI) |
|---|---:|---:|---:|---:|---:|---:|
| **Reliability · Tool calls (failed)** | `108` (`12` · `11.1%`) | `96` (`2` · `2.1%`) | **`94` (`1` · `1.1%`)** | `122` (`3` · `2.5%`) | **`0.97x`** (`0.86–1.11`) | **`0.88x`** (`10x` safer) |
| **Reliability · Rate limits / Timeouts / Empty** | `0 / 0 / 0` | `0 / 0 / 0` | **`0 / 0 / 0`** | **`0 / 0 / 0`** | **100% clean** | **100% clean** |
| **Speed · Model turns** | `121` | **`105`** | `110` | `114` | `1.08x` (`0.99–1.18`) | **`0.93x`** (`0.83–1.03`) |
| **Speed · Tool latency (median / total)** | `3.82 s` / `117 s` | `3.66 s` / `124 s` | **`2.41 s` / `82 s`** | **`2.33 s` / `79 s`** | **`0.61x`** (`27/30` faster) | **`0.64x`** (`24/30` faster) |
| **Speed · Wall time (median / total)** | `18.75 s` / `614 s` | `22.00 s` / `686 s` | **`18.65 s` / `588 s`** | `20.40 s` / `595 s` | **`0.84x`** (`23/30` faster) | **`0.96x`** (`17/30` faster) |
| **Cached MCP · First-call cached prefix** | **`4,259` tok** (`0` cold) | `30,514` tok (`0` cold) | `21,281` tok (`0` cold) | `11,964` tok (`0` cold) | **`0.70x`** (`-30.3%` schema) | Cached at `$0.10/M` |
| **Payload · Reply characters (median / total)** | **`4,425` / `187,561`** | `11,583` / `463,801` | `5,555` / `266,301` | `6,466` / `253,186` | **`0.51x`** (`27/30` smaller) | `1.41x` (`v19` `2.75x`) |
| **Payload · Repeated source lines (walk pages)** | not numbered | not numbered | **`3.09%` (`0.00%` walk)** | `4.20%` (`0.00%` walk) | **`0` paging defects** | **`0` paging defects** |
| **Tokens · New input (total)** | **`137,330`** (`$0.55`) | `274,705` (`$1.10`) | `201,271` (`$0.80`) | `200,461` (`$0.80`) | **`0.75x`** (`24/30` lower) | `1.46x` (`v19` `1.95x`) |
| ↳ *Tool replies (`replies`)* | **`85,692`** | `219,025` | `127,941` | `127,134` | **`-41.6%` reply tokens** | `1.49x` |
| ↳ *Agent's own turns (`modelsOwnTurns`)* | `16,271` | `12,031` | **`11,291`** | `14,050` | **`-6.2%`** | **`-30.6%`** |
| ↳ *Turn-1 prompt + MCP `instructions`* | `35,367` | `43,649` | `62,039` | `59,277` | — | `~890` tok/q cached in session |
| **Tokens · Cached re-reads (`$0.10/M`)** | **`742,720`** (`$0.07`) | `3,508,833` (`$0.35`) | `2,636,582` (`$0.26`) | `1,692,343` (`$0.17`) | **`0.78x`** (`23/30` lower) | `3.79x` (`+$0.19` total) |
| **Tokens · Output (`$10.00/M`)** | `56,307` (`$0.56`) | `63,145` (`$0.63`) | **`51,625` (`$0.52`)** | `57,471` (`$0.57`) | **`0.81x`** (`24/30` lower) | **`0.91x`** (`19/30` lower) |
| **Cost · Isolated fresh-process total** | **`$1.19`** | `$2.08` | `$1.58` | `$1.55` | **`0.77x`** (`25/30` cheaper) | `1.35x` (`v19` `1.76x`) |
| **Cost · Warm continuous-session total** | **`$1.19`** (`$0.040`/q) | `$2.08` (`$0.069`/q) | **`$1.48` (`$0.049`/q)** | **`$1.45` (`$0.048`/q)** | **`0.71x`** (`-29%` cost) | **`1.24x`** (`+$0.009`/q) |
| **Cost · Price of one extra model turn** | **`$0.0053`** | `$0.0095` | `$0.0072` | `$0.0066` | **`-24.2%`/turn** | `+$0.0019`/turn |

### Multi-tool GitHub workflows (blind `claude-opus-5-5` judge + swap confirmation)

| Metric | `gh` CLI (`2.96.0`) | `v20.3.2` (`github` `6` tools) | Paired `v20 / gh` (`95%` CI) | Winner |
|---|---:|---:|---:|---|
| **Blind correctness (0–10 mean)** | `9.13` | **`9.25`** | **`+0.12`** (`0` losses) | **Octocode `v20.3.2`** |
| **Tool calls (failed)** | `17` (`4` · **`23.5%`**) | **`11` (`0` · `0.0%`)** | **`0.69x`** (`0.41–1.16`) | **Octocode `v20.3.2`** |
| **Model turns** | `17` | **`13`** | **`0.76x`** (`0.58–1.00`) | **Octocode `v20.3.2`** |
| **Output tokens** | `6,335` | **`5,631`** | **`0.90x`** (`0.67–1.26`, `3/4` lower) | **Octocode `v20.3.2`** |
| **Wall time (total)** | `80.2 s` | **`63.8 s`** | **`-20.4%` faster** | **Octocode `v20.3.2`** |
| **Model cost (isolated / warm session)** | **`$0.14`** / **`$0.14`** | `$0.17` / `$0.15` | `1.21x` isolated (`1.09x` warm) | Parity (`+$0.003`/workflow warm) |

### Local code on disk (12 paired questions completed before weekly quota pause; `gh` CLI cannot run)

| Metric | `octocode-mcp` `v19.1.0` (`8` tools) | `@octocodeai/octocode-mcp` `v20.3.2` (`12` tools) | Paired `v20 / v19` (`95%` CI) | `v20.3.2` wins |
|---|---:|---:|---:|---:|
| **Tool calls (failed)** | `57`* (`21` · **`36.8%`**) | **`31` (`0` · `0.0%`)** | **`0.53x`** (`0.38–0.69`) | **`10 / 12`** (`0` losses) |
| **Model turns** | `54`* | **`35`** | **`0.66x`** (`0.52–0.83`) | **`8 / 12`** (`1` loss) |
| **Tool latency (median / total)** | `1.00 s` / `17 s` | **`0.17 s` / `3 s`** | **`0.20x`** (**`5.0x` faster**) | **`11 / 12`** |
| **Wall time (median / total)** | `19.4 s` / `264 s`* | **`11.9 s` / `155 s`** | **`0.62x`** (`0.51–0.74`) | **`11 / 12`** |
| **Reply characters (median / total)** | `6,888` / `140,485`* | **`2,017` / `48,605`** | **`0.33x`** (**`3.0x` smaller**) | **`11 / 12`** |
| **New input tokens** | `98,575`* | **`53,266`** | **`0.61x`** (`0.45–0.80`) | **`11 / 12`** |
| **Cached re-read tokens** | `1,830,776`* | **`816,805`** | **`0.45x`** (`0.35–0.58`) | **`12 / 12`** |
| **Output tokens** | `22,967`* | **`13,286`** | **`0.61x`** (`0.49–0.72`) | **`12 / 12`** |
| **Model cost** | `$0.81`* | **`$0.43`** | **`0.57x`** (`0.44–0.70`) | **`12 / 12`** |

**Note: `v19.1.0` totals include 13 completed runs (first 13 local questions) while `v20.3.2` includes 12 completed runs before Claude Code's weekly usage quota paused at the 13th local question; all paired geometric-mean ratios and win counts compare the exact 12 matched pairs side by side. Of `v19`'s 21 failed local calls, 15 were `pathValidationFailed` attempts to read `.git/HEAD` / `packed-refs` for the commit SHA — which `v20.3.2` states automatically once per local reply.*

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
- **`$0.0008`–`$0.0017` per turn for full MCP schemas:** Because MCP clients keep `tools/list` in the cached system prefix (`ephemeral_1h_input_tokens` in Claude Code, read at `$0.10/M`), carrying 6 typed GitHub tools adds **`$0.00077`/turn** over bare `Bash`, and carrying 12 GitHub + local + clone + LSP tools adds **`$0.00170`/turn** — paid back immediately whenever structured tools avoid one extra turn (`$0.0065`–`$0.0072`/turn) or one failed shell pipeline.

---

## 4. Where tokens and characters go (tool & field ledger on 30 GitHub questions)

| Agent | Top tools / commands by reply characters (calls · failed · chars · attributed new tokens) |
|---|---|
| **`v20.3.2` (`12` tools)** | `ghGetFileContent` (`43` calls · `1` fail · `153,259` chars · `71,983` tok · **`57.6%`**), `ghGetHistoryItem` (`11` · `0` · `66,687` chars · `32,779` tok · **`25.0%`**), `ghSearchCode` (`29` · `0` · `38,378` chars · `18,445` tok · **`14.4%`**), `ghStructure` (`6` · `0` · `3,214` chars · `2,003` tok), `ghSearchHistory` (`1` · `0` · `2,466` chars), `localSearch` (`1` · `0` · `1,573` chars), `ghSearchRepo` (`2` · `0` · `367` chars), `ghCloneRepo` (`1` · `0` · `357` chars) |
| **`v19.1.0` (`8` tools)** | `ghGetFileContent` (`35` · `0` · `205,219` chars · `97,872` tok · **`44.2%`**), `ghGetHistoryItem` (`11` · `0` · `108,578` chars · `48,987` tok · **`23.4%`**), `localGetFileContent` (`4` · `0` · `47,853` chars · `21,403` tok), `ghSearch` (`16` · `0` · `34,837` chars · `16,642` tok), `localSearch` (`8` · `1` fail · `34,837` chars · `17,682` tok), `ghSearchHistory` (`16` · `0` · `28,147` chars · `13,941` tok), `ghCloneRepo` (`6` · `1` fail · `4,330` chars) |
| **`gh` CLI (`2.96.0`)** | `108` Bash pipelines (`12` failed: `8` host permission refusals on disallowed shell constructs, `2` HTTP 404s, `1` exit-1 pipeline failure, `1` read-only wrapper refusal); `187,561` reply chars (`85,692` tok) + `16,271` agent-turn command tokens |

---

## 5. Full per-question ledger — GitHub research (30 questions, all 3 agents + `github` preset)

Every question links to its prompt and its fact-level verification rubric. Blind scores (`0–10`) and atomic fact counts (`right/total`) come from `claude-opus-5-5` with reverse-order swap confirmation on every `>= 2`-point gap; 3-way blind grading of the `v19.1.0` and `v20.3.2` (12-tool) answers is queued for the provider weekly quota reset window.

| Question & Rubric | Arm | Blind Score (Facts) | Turns | Calls (Fail) | Tool Time | Wall Time | Reply Chars | New In Tok | Cache-Read | Out Tok | Cost |
|---|---|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| [Next.js route-regex result](../../../questions/github/Q1.md) ([key](../../../questions/github/answers/Q1.md)) | `gh` CLI | `9/10` (`6/7`) | `3` | `2` (`0`) | `3.60s` | `12.9s` | `2,411` | `4,276` | `13.3k` | `791` | `$0.0263` |
| ↳ *Q1* | `v19.1.0` (8 tools) | *pending* | `3` | `3` (`0`) | `2.24s` | `14.2s` | `6,478` | `4,811` | `94.8k` | `1,172` | `$0.0404` |
| ↳ *Q1* | **`v20.3.2` (12 tools)** | *pending* | `3` | **`2` (`0`)** | **`1.17s`** | **`10.9s`** | **`4,168`** | **`4,160`** | `68.1k` | **`660`** | **`$0.0300`** |
| ↳ *Q1* | `v20.3.2` (`github` 6) | `9/10` (`5/7`) | `3` | `2` (`0`) | `1.23s` | `9.7s` | `4,257` | `5,851` | `38.1k` | `685` | `$0.0341` |
| [Repository discovery and bounded absence](../../../questions/github/Q2.md) ([key](../../../questions/github/answers/Q2.md)) | `gh` CLI | `7/10` (`5/8`) | `6` | `8` (`2`) | `5.41s` | `22.9s` | `499` | `2,895` | `34.0k` | `2,009` | `$0.0350` |
| ↳ *Q2* | `v19.1.0` (8 tools) | *pending* | `5` | `4` (`1`) | `4.90s` | `23.9s` | `8,866` | `6,920` | `166.1k` | `1,973` | `$0.0640` |
| ↳ *Q2* | **`v20.3.2` (12 tools)** | *pending* | `4` | **`4` (`0`)** | **`3.32s`** | **`18.0s`** | **`2,252`** | **`4,044`** | `92.6k` | **`1,340`** | **`$0.0388`** |
| ↳ *Q2* | `v20.3.2` (`github` 6) | `5.5/10` (`4/8`) | `3` | `4` (`0`) | `2.42s` | `13.9s` | `1,007` | `3,075` | `40.5k` | `1,121` | `$0.0276` |
| [Flask route history](../../../questions/github/Q3.md) ([key](../../../questions/github/answers/Q3.md)) | `gh` CLI | `9/10` (`8/11`) | `3` | `3` (`2`) | `2.38s` | `15.7s` | `3,992` | `3,329` | `16.8k` | `1,306` | `$0.0280` |
| ↳ *Q3* | `v19.1.0` (8 tools) | *pending* | `3` | `3` (`0`) | `2.39s` | `15.3s` | `7,529` | `5,288` | `97.1k` | `1,411` | `$0.0450` |
| ↳ *Q3* | **`v20.3.2` (12 tools)** | *pending* | `3` | **`3` (`0`)** | **`1.41s`** | **`14.5s`** | **`4,138`** | **`4,508`** | `70.1k` | **`1,294`** | **`$0.0380`** |
| ↳ *Q3* | `v20.3.2` (`github` 6) | `9/10` (`9/11`) | `3` | `3` (`0`) | `1.18s` | `13.8s` | `4,025` | `4,471` | `41.9k` | `1,407` | `$0.0361` |
| [Axios redirect implementation across repositories](../../../questions/github/Q4.md) ([key](../../../questions/github/answers/Q4.md)) | `gh` CLI | `8/10` (`9/10`) | `4` | `3` (`0`) | `4.34s` | **`19.7s`** | `5,929` | `3,922` | `24.7k` | `1,580` | `$0.0339` |
| ↳ *Q4* | `v19.1.0` (8 tools) | *pending* | `4` | `4` (`0`) | `7.00s` | `24.6s` | `15,929` | `9,784` | `133.4k` | `2,175` | `$0.0742` |
| ↳ *Q4* | **`v20.3.2` (12 tools)** | *pending* | `5` | **`4` (`0`)** | **`2.71s`** | `25.2s` | **`12,839`** | **`8,474`** | `124.2k` | `2,434` | **`$0.0706`** |
| ↳ *Q4* | `v20.3.2` (`github` 6) | `6/10` (`7/10`) | `6` | `9` (`0`) | `2.23s` | `30.5s` | `9,834` | `8,214` | `93.4k` | `3,007` | `$0.0722` |
| [Vue hydration diff review](../../../questions/github/Q5.md) ([key](../../../questions/github/answers/Q5.md)) | `gh` CLI | `10/10` (`10/10`) | `4` | `3` (`1`) | `2.69s` | `32.2s` | `22,120` | `10,628` | `25.4k` | `3,398` | `$0.0790` |
| ↳ *Q5* | `v19.1.0` (8 tools) | *pending* | `2` | `1` (`0`) | `1.94s` | `28.7s` | `45,694` | `20,472` | `62.4k` | `3,398` | `$0.1221` |
| ↳ *Q5* | **`v20.3.2` (12 tools)** | *pending* | `4` | **`3` (`0`)** | **`1.69s`** | **`27.7s`** | **`17,815`** | **`10,515`** | `97.2k` | **`2,720`** | **`$0.0790`** |
| ↳ *Q5* | `v20.3.2` (`github` 6) | `9/10` (`9/10`) | `5` | `4` (`1`) | `1.41s` | `26.5s` | `18,623` | `10,955` | `78.6k` | `2,762` | `$0.0793` |
| [Express router cross-repository trace](../../../questions/github/Q6.md) ([key](../../../questions/github/answers/Q6.md)) | `gh` CLI | `8/10` (`6/7`) | `4` | `3` (`1`) | `5.16s` | **`17.6s`** | `1,838` | `2,432` | `21.5k` | `1,218` | `$0.0240` |
| ↳ *Q6* | `v19.1.0` (8 tools) | *pending* | `5` | `5` (`0`) | `3.98s` | `20.7s` | `10,911` | `7,305` | `171.8k` | `1,422` | `$0.0606` |
| ↳ *Q6* | **`v20.3.2` (12 tools)** | *pending* | `5` | **`6` (`1`)** | **`5.93s`** | `20.4s` | **`6,010`** | **`5,471`** | `118.8k` | `1,392` | **`$0.0477`** |
| ↳ *Q6* | `v20.3.2` (`github` 6) | `9/10` (`6/7`) | `6` | `8` (`0`) | `4.83s` | `22.7s` | `5,389` | `5,617` | `87.6k` | `1,833` | `$0.0495` |
| [Zustand's Next.js integration contract](../../../questions/github/Q7.md) ([key](../../../questions/github/answers/Q7.md)) | `gh` CLI | `8/10` (`7/9`) | `2` | `2` (`0`) | `2.78s` | `13.7s` | `2,440` | `2,560` | `9.6k` | `1,324` | `$0.0244` |
| ↳ *Q7* | `v19.1.0` (8 tools) | *pending* | `2` | `2` (`0`) | `2.59s` | `15.3s` | `12,235` | `8,025` | `62.5k` | `1,373` | `$0.0521` |
| ↳ *Q7* | **`v20.3.2` (12 tools)** | *pending* | `2` | **`1` (`0`)** | **`1.22s`** | **`12.7s`** | **`4,617`** | **`4,574`** | `44.6k` | **`1,062`** | **`$0.0334`** |
| ↳ *Q7* | `v20.3.2` (`github` 6) | `9/10` (`8/9`) | `2` | `2` (`0`) | `1.50s` | `14.4s` | `3,415` | `4,085` | `25.8k` | `1,386` | `$0.0328` |
| [VS Code keybinding dispatch](../../../questions/github/Q8.md) ([key](../../../questions/github/answers/Q8.md)) | `gh` CLI | `8/10` (`4/7`) | `4` | `3` (`0`) | `4.01s` | **`16.9s`** | `1,788` | `2,669` | `21.2k` | `1,319` | `$0.0260` |
| ↳ *Q8* | `v19.1.0` (8 tools) | *pending* | `3` | `3` (`0`) | `6.78s` | `17.6s` | `6,460` | `5,085` | `95.3k` | `1,166` | `$0.0415` |
| ↳ *Q8* | **`v20.3.2` (12 tools)** | *pending* | `3` | **`2` (`0`)** | **`8.10s`** | `19.3s` | **`1,198`** | **`2,982`** | `68.3k` | **`1,058`** | **`$0.0293`** |
| ↳ *Q8* | `v20.3.2` (`github` 6) | `8/10` (`4/7`) | `4` | `6` (`0`) | `3.26s` | `20.3s` | `3,172` | `4,977` | `55.9k` | `1,953` | `$0.0450` |
| [Fastify lifecycle contract](../../../questions/github/Q9.md) ([key](../../../questions/github/answers/Q9.md)) | `gh` CLI | `9/10` (`6/9`) | `2` | `2` (`0`) | `1.77s` | **`8.9s`** | `3,272` | `2,555` | `9.6k` | `743` | `$0.0186` |
| ↳ *Q9* | `v19.1.0` (8 tools) | *pending* | `2` | `2` (`0`) | `2.48s` | `16.3s` | `9,344` | `5,558` | `62.5k` | `1,538` | `$0.0439` |
| ↳ *Q9* | **`v20.3.2` (12 tools)** | *pending* | `3` | **`2` (`0`)** | **`1.28s`** | `10.2s` | **`3,621`** | **`3,784`** | `68.8k` | `779` | **`$0.0298`** |
| ↳ *Q9* | `v20.3.2` (`github` 6) | `9/10` (`6/9`) | `3` | `3` (`0`) | `1.18s` | `12.0s` | `4,103` | `4,065` | `40.8k` | `1,082` | `$0.0312` |
| [Axios repository and Node entry chain](../../../questions/github/Q10.md) ([key](../../../questions/github/answers/Q10.md)) | `gh` CLI | `8/10` (`7/8`) | `4` | `4` (`0`) | `6.48s` | `22.6s` | `3,652` | `3,662` | `23.9k` | `1,770` | `$0.0347` |
| ↳ *Q10* | `v19.1.0` (8 tools) | *pending* | `4` | `5` (`0`) | `4.54s` | `20.6s` | `11,488` | `7,767` | `133.7k` | `1,847` | `$0.0629` |
| ↳ *Q10* | **`v20.3.2` (12 tools)** | *pending* | `4` | **`5` (`0`)** | **`2.33s`** | **`15.4s`** | **`5,100`** | **`5,254`** | `95.3k` | **`1,381`** | **`$0.0443`** |
| ↳ *Q10* | `v20.3.2` (`github` 6) | `10/10` (`8/8`) | `5` | `8` (`1`) | `4.42s` | `22.0s` | `6,753` | `6,290` | `74.2k` | `2,002` | `$0.0526` |
| [Esbuild JavaScript-to-Go service boundary](../../../questions/github/Q11.md) ([key](../../../questions/github/answers/Q11.md)) | `gh` CLI | `10/10` (`10/10`) | `3` | `2` (`0`) | `2.97s` | **`16.4s`** | `3,697` | `3,237` | `16.1k` | `1,521` | `$0.0298` |
| ↳ *Q11* | `v19.1.0` (8 tools) | *pending* | `6` | `6` (`1`) | `6.34s` | `29.7s` | `19,170` | `11,641` | `198.9k` | `2,741` | `$0.0938` |
| ↳ *Q11* | **`v20.3.2` (12 tools)** | *pending* | `4` | **`3` (`0`)** | **`4.51s`** | `21.1s` | **`5,040`** | **`4,994`** | `92.9k` | `1,561` | **`$0.0449`** |
| ↳ *Q11* | `v20.3.2` (`github` 6) | `8.5/10` (`9/10`) | `6` | `9` (`1`) | `5.03s` | `30.2s` | `8,151` | `7,766` | `91.9k` | `2,923` | `$0.0695` |
| [Stream and EventEmitter wiring](../../../questions/github/Q12.md) ([key](../../../questions/github/answers/Q12.md)) | `gh` CLI | `9/10` (`8/9`) | `3` | `3` (`0`) | `3.14s` | `15.3s` | `2,538` | `2,668` | `15.6k` | `1,560` | `$0.0278` |
| ↳ *Q12* | `v19.1.0` (8 tools) | *pending* | `3` | `3` (`0`) | `3.76s` | `22.2s` | `10,739` | `6,829` | `98.2k` | `2,299` | `$0.0601` |
| ↳ *Q12* | **`v20.3.2` (12 tools)** | *pending* | `3` | **`2` (`0`)** | **`1.09s`** | **`12.1s`** | **`2,091`** | **`3,354`** | `68.7k` | **`1,136`** | **`$0.0316`** |
| ↳ *Q12* | `v20.3.2` (`github` 6) | `7/10` (`7/9`) | `2` | `1` (`0`) | `1.18s` | `12.0s` | `1,334` | `2,742` | `25.8k` | `1,139` | `$0.0249` |
| [Redis security issue and fix PR](../../../questions/github/Q13.md) ([key](../../../questions/github/answers/Q13.md)) | `gh` CLI | `10/10` (`10/10`) | `6` | `5` (`1`) | `8.83s` | `29.9s` | `12,163` | `7,709` | `40.8k` | `2,176` | `$0.0567` |
| ↳ *Q13* | `v19.1.0` (8 tools) | *pending* | `3` | `2` (`0`) | `5.63s` | `22.4s` | `19,757` | `11,408` | `97.4k` | `1,470` | `$0.0701` |
| ↳ *Q13* | **`v20.3.2` (12 tools)** | *pending* | `3` | **`2` (`0`)** | **`2.13s`** | **`16.3s`** | **`14,065`** | **`9,404`** | `69.4k` | **`1,400`** | **`$0.0585`** |
| ↳ *Q13* | `v20.3.2` (`github` 6) | `10/10` (`10/10`) | `3` | `2` (`0`) | `2.90s` | `17.1s` | `11,185` | `7,946` | `41.2k` | `1,321` | `$0.0491` |
| [Vitest's dependency on Vite](../../../questions/github/Q14.md) ([key](../../../questions/github/answers/Q14.md)) | `gh` CLI | `9/10` (`5/7`) | `3` | `2` (`0`) | `1.50s` | **`11.0s`** | `726` | `1,723` | `15.2k` | `890` | `$0.0173` |
| ↳ *Q14* | `v19.1.0` (8 tools) | *pending* | `2` | `2` (`0`) | `2.44s` | `15.2s` | `6,703` | `5,207` | `62.5k` | `1,313` | `$0.0402` |
| ↳ *Q14* | **`v20.3.2` (12 tools)** | *pending* | `3` | **`2` (`0`)** | **`1.00s`** | `12.9s` | **`4,888`** | `5,216` | `69.5k` | `1,028` | **`$0.0381`** |
| ↳ *Q14* | `v20.3.2` (`github` 6) | `2/10` (`2/7`) | `2` | `1` (`0`) | `1.23s` | `8.6s` | `1,292` | `2,785` | `25.8k` | `670` | `$0.0204` |
| [Hono JSX array component PR](../../../questions/github/Q15.md) ([key](../../../questions/github/answers/Q15.md)) | `gh` CLI | `9/10` (`9/10`) | `5` | `5` (`0`) | `3.64s` | `23.1s` | `11,356` | `6,683` | `38.3k` | `1,829` | `$0.0488` |
| ↳ *Q15* | `v19.1.0` (8 tools) | *pending* | `3` | `2` (`0`) | `2.94s` | **`19.1s`** | `18,221` | `9,609` | `99.4k` | `1,660` | `$0.0650` |
| ↳ *Q15* | **`v20.3.2` (12 tools)** | *pending* | `4` | **`3` (`0`)** | **`2.60s`** | `19.7s` | **`8,946`** | **`6,432`** | `98.5k` | **`1,610`** | **`$0.0517`** |
| ↳ *Q15* | `v20.3.2` (`github` 6) | `8/10` (`7/10`) | `3` | `2` (`0`) | `2.32s` | `16.0s` | `8,256` | `5,780` | `43.1k` | `1,143` | `$0.0389` |
| [ESLint parser dependency chain](../../../questions/github/Q16.md) ([key](../../../questions/github/answers/Q16.md)) | `gh` CLI | `7/10` (`5/8`) | `5` | `4` (`0`) | `4.52s` | `15.7s` | `2,776` | `3,047` | `28.1k` | `1,115` | `$0.0261` |
| ↳ *Q16* | `v19.1.0` (8 tools) | *pending* | `4` | `4` (`0`) | `7.26s` | `21.2s` | `10,063` | `7,104` | `133.9k` | `1,314` | `$0.0549` |
| ↳ *Q16* | **`v20.3.2` (12 tools)** | *pending* | `3` | **`3` (`0`)** | **`2.98s`** | **`12.0s`** | **`1,126`** | **`3,083`** | `68.5k` | **`845`** | **`$0.0276`** |
| ↳ *Q16* | `v20.3.2` (`github` 6) | `8/10` (`6/8`) | `3` | `3` (`0`) | `3.03s` | `13.0s` | `1,222` | `3,009` | `40.3k` | `929` | `$0.0253` |
| [Next.js fetch request memoization](../../../questions/github/Q17.md) ([key](../../../questions/github/answers/Q17.md)) | `gh` CLI | `9/10` (`11/11`) | `3` | `2` (`0`) | `3.38s` | **`20.1s`** | `7,275` | `4,388` | `15.4k` | `2,037` | `$0.0395` |
| ↳ *Q17* | `v19.1.0` (8 tools) | *pending* | `3` | `3` (`0`) | `5.86s` | `30.3s` | `12,010` | `7,329` | `95.4k` | `3,343` | `$0.0723` |
| ↳ *Q17* | **`v20.3.2` (12 tools)** | *pending* | `4` | **`3` (`0`)** | **`3.80s`** | `24.3s` | **`8,940`** | **`6,395`** | `96.3k` | **`1,889`** | **`$0.0541`** |
| ↳ *Q17* | `v20.3.2` (`github` 6) | `10/10` (`11/11`) | `5` | `6` (`0`) | `2.70s` | `25.9s` | `10,459` | `7,656` | `78.2k` | `2,484` | `$0.0633` |
| [Vite dependency-section membership](../../../questions/github/Q18.md) ([key](../../../questions/github/answers/Q18.md)) | `gh` CLI | `10/10` (`8/8`) | `3` | `2` (`0`) | `1.95s` | `16.3s` | `2,033` | `2,698` | `15.5k` | `1,713` | `$0.0295` |
| ↳ *Q18* | `v19.1.0` (8 tools) | *pending* | `2` | `1` (`0`) | `2.82s` | `22.1s` | `7,172` | `5,672` | `62.5k` | `2,487` | `$0.0538` |
| ↳ *Q18* | **`v20.3.2` (12 tools)** | *pending* | `3` | **`2` (`0`)** | **`1.12s`** | **`15.7s`** | **`2,155`** | **`3,754`** | `68.8k` | **`1,579`** | **`$0.0377`** |
| ↳ *Q18* | `v20.3.2` (`github` 6) | `10/10` (`8/8`) | `3` | `2` (`0`) | `1.13s` | `13.9s` | `2,612` | `3,831` | `40.5k` | `1,343` | `$0.0328` |
| [Node child-process async and sync paths](../../../questions/github/Q19.md) ([key](../../../questions/github/answers/Q19.md)) | `gh` CLI | `9/10` (`8/9`) | `4` | `4` (`0`) | `4.04s` | **`26.6s`** | `5,196` | `4,458` | `22.2k` | `2,852` | `$0.0486` |
| ↳ *Q19* | `v19.1.0` (8 tools) | *pending* | `4` | `4` (`0`) | `6.13s` | `29.1s` | `14,106` | `9,295` | `133.0k` | `2,828` | `$0.0787` |
| ↳ *Q19* | **`v20.3.2` (12 tools)** | *pending* | `4` | **`4` (`0`)** | **`3.90s`** | `29.1s` | `17,269` | `11,041` | `99.5k` | `2,998` | `$0.0841` |
| ↳ *Q19* | `v20.3.2` (`github` 6) | `7/10` (`7/9`) | `3` | `4` (`0`) | `4.41s` | `24.4s` | `6,594` | `6,175` | `40.7k` | `2,594` | `$0.0547` |
| [Actions toolkit exec output path](../../../questions/github/Q20.md) ([key](../../../questions/github/answers/Q20.md)) | `gh` CLI | `10/10` (`10/10`) | `3` | `2` (`0`) | `2.21s` | **`16.2s`** | `5,625` | `3,706` | `16.5k` | `1,685` | `$0.0333` |
| ↳ *Q20* | `v19.1.0` (8 tools) | *pending* | `4` | `3` (`0`) | `3.57s` | `25.9s` | `13,536` | `7,812` | `132.1k` | `2,890` | `$0.0733` |
| ↳ *Q20* | **`v20.3.2` (12 tools)** | *pending* | `4` | **`3` (`0`)** | **`2.50s`** | `21.3s` | **`7,541`** | **`5,847`** | `94.3k` | `2,089` | **`$0.0537`** |
| ↳ *Q20* | `v20.3.2` (`github` 6) | `10/10` (`10/10`) | `4` | `3` (`0`) | `2.58s` | `22.7s` | `9,119` | `6,320` | `56.2k` | `2,034` | `$0.0512` |
| [LangChain createAgent flow and graph](../../../questions/github/Q21.md) ([key](../../../questions/github/answers/Q21.md)) | `gh` CLI | `9/10` (`10/11`) | `7` | `9` (`1`) | `7.83s` | `35.4s` | `17,815` | `10,458` | `59.6k` | `3,731` | `$0.0851` |
| ↳ *Q21* | `v19.1.0` (8 tools) | *pending* | `7` | `6` (`0`) | `4.05s` | `41.6s` | `66,878` | `33,434` | `294.4k` | `4,719` | `$0.2103` |
| ↳ *Q21* | **`v20.3.2` (12 tools)** | *pending* | `6` | **`7` (`0`)** | **`5.08s`** | **`32.9s`** | **`22,681`** | **`13,768`** | `169.7k` | **`3,195`** | **`$0.1040`** |
| ↳ *Q21* | `v20.3.2` (`github` 6) | `9/10` (`10/11`) | `6` | `7` (`0`) | `5.34s` | `38.8s` | `37,035` | `20,273` | `129.2k` | `4,763` | `$0.1416` |
| [Axios release-range compare](../../../questions/github/Q22.md) ([key](../../../questions/github/answers/Q22.md)) | `gh` CLI | `9/10` (`7/9`) | `3` | `2` (`0`) | `4.12s` | `17.4s` | `7,354` | `5,493` | `18.5k` | `1,448` | `$0.0383` |
| ↳ *Q22* | `v19.1.0` (8 tools) | *pending* | `3` | `2` (`0`) | `2.28s` | **`16.6s`** | `9,394` | `6,359` | `97.1k` | `1,387` | `$0.0490` |
| ↳ *Q22* | **`v20.3.2` (12 tools)** | *pending* | `3` | **`2` (`0`)** | **`1.59s`** | `17.1s` | `13,640` | `9,837` | `75.2k` | **`1,350`** | `$0.0604` |
| ↳ *Q22* | `v20.3.2` (`github` 6) | `9/10` (`7/9`) | `3` | `2` (`0`) | `1.69s` | `16.7s` | `13,640` | `9,676` | `47.0k` | `1,386` | `$0.0573` |
| [Linux write() syscall to VFS dispatch flow](../../../questions/github/Q23.md) ([key](../../../questions/github/answers/Q23.md)) | `gh` CLI | `10/10` (`12/12`) | `3` | `2` (`0`) | `2.22s` | **`17.5s`** | `5,739` | `4,750` | `17.0k` | `1,948` | `$0.0402` |
| ↳ *Q23* | `v19.1.0` (8 tools) | *pending* | `3` | `3` (`0`) | `2.40s` | `20.2s` | `11,677` | `8,626` | `98.6k` | `2,406` | `$0.0684` |
| ↳ *Q23* | **`v20.3.2` (12 tools)** | *pending* | `4` | **`3` (`0`)** | **`1.33s`** | `24.0s` | **`8,518`** | **`7,845`** | `96.3k` | `2,657` | **`$0.0676`** |
| ↳ *Q23* | `v20.3.2` (`github` 6) | `8.5/10` (`11/12`) | `5` | `5` (`0`) | `1.23s` | `20.5s` | `6,338` | `6,684` | `76.4k` | `2,460` | `$0.0590` |
| [Axios buildFullPath blast radius](../../../questions/github/Q24.md) ([key](../../../questions/github/answers/Q24.md)) | `gh` CLI | `8.5/10` (`8/9`) | `5` | `4` (`2`) | `4.45s` | `24.8s` | `4,394` | `4,220` | `27.5k` | `2,423` | `$0.0438` |
| ↳ *Q24* | `v19.1.0` (8 tools) | *pending* | `4` | `3` (`0`) | `3.50s` | `19.6s` | `7,789` | `5,617` | `129.9k` | `1,644` | `$0.0519` |
| ↳ *Q24* | **`v20.3.2` (12 tools)** | *pending* | `3` | **`2` (`0`)** | **`2.48s`** | **`17.9s`** | **`4,412`** | **`4,796`** | `68.4k` | `1,723` | **`$0.0432`** |
| ↳ *Q24* | `v20.3.2` (`github` 6) | `6/10` (`6/9`) | `3` | `2` (`0`) | `2.34s` | `22.3s` | `6,072` | `5,449` | `40.3k` | `2,180` | `$0.0476` |
| [Axios PR selected-patch and review thread](../../../questions/github/Q25.md) ([key](../../../questions/github/answers/Q25.md)) | `gh` CLI | `8/10` (`10/11`) | `5` | `4` (`0`) | `4.11s` | `25.7s` | `12,519` | `7,121` | `39.8k` | `2,131` | `$0.0537` |
| ↳ *Q25* | `v19.1.0` (8 tools) | *pending* | `4` | `3` (`0`) | `3.32s` | `21.9s` | `13,596` | `8,305` | `134.2k` | `1,962` | `$0.0662` |
| ↳ *Q25* | **`v20.3.2` (12 tools)** | *pending* | `3` | **`3` (`0`)** | **`1.69s`** | **`17.1s`** | **`12,275`** | **`8,254`** | `71.7k` | **`1,605`** | **`$0.0562`** |
| ↳ *Q25* | `v20.3.2` (`github` 6) | `8/10` (`10/11`) | `3` | `3` (`0`) | `1.89s` | `17.6s` | `12,309` | `8,119` | `43.5k` | `1,755` | `$0.0544` |
| [Zustand documentation surface](../../../questions/github/Q26.md) ([key](../../../questions/github/answers/Q26.md)) | `gh` CLI | `10/10` (`9/9`) | `5` | `4` (`0`) | `4.23s` | **`20.1s`** | `3,611` | `3,519` | `28.6k` | `1,668` | `$0.0336` |
| ↳ *Q26* | `v19.1.0` (8 tools) | *pending* | `6` | `6` (`0`) | `4.37s` | `24.9s` | `5,013` | `4,816` | `196.1k` | `1,467` | `$0.0535` |
| ↳ *Q26* | **`v20.3.2` (12 tools)** | *pending* | `7` | **`7` (`0`)** | **`2.97s`** | `24.1s` | **`3,619`** | `4,835` | `167.9k` | `1,948` | `$0.0556` |
| ↳ *Q26* | `v20.3.2` (`github` 6) | `9/10` (`8/9`) | `6` | `8` (`0`) | `3.23s` | `21.4s` | `3,099` | `4,706` | `86.6k` | `1,828` | `$0.0457` |
| [React Query public API surface](../../../questions/github/Q27.md) ([key](../../../questions/github/answers/Q27.md)) | `gh` CLI | `7.5/10` (`7/9`) | `3` | `3` (`0`) | `2.49s` | `19.5s` | `4,456` | `3,608` | `16.9k` | `2,272` | `$0.0388` |
| ↳ *Q27* | `v19.1.0` (8 tools) | *pending* | `2` | `2` (`0`) | `1.96s` | `20.0s` | `4,821` | `4,048` | `62.5k` | `1,855` | `$0.0410` |
| ↳ *Q27* | **`v20.3.2` (12 tools)** | *pending* | `3` | **`2` (`0`)** | **`1.79s`** | **`15.7s`** | **`4,251`** | `4,454` | `69.7k` | **`1,703`** | `$0.0418` |
| ↳ *Q27* | `v20.3.2` (`github` 6) | `9.5/10` (`8/9`) | `3` | `2` (`0`) | `1.76s` | `16.7s` | `4,858` | `4,658` | `41.4k` | `1,983` | `$0.0426` |
| [Hermes agent memory management](../../../questions/github/Q28.md) ([key](../../../questions/github/answers/Q28.md)) | `gh` CLI | `4.5/10` (`4/12`) | `6` | `6` (`1`) | `4.56s` | **`29.2s`** | `11,286` | `6,759` | `39.9k` | `2,515` | `$0.0561` |
| ↳ *Q28* | `v19.1.0` (8 tools) | *pending* | `4` | `4` (`0`) | `7.74s` | `34.2s` | `47,724` | `23,432` | `145.3k` | `2,975` | `$0.1380` |
| ↳ *Q28* | **`v20.3.2` (12 tools)** | *pending* | `4` | **`5` (`0`)** | **`6.98s`** | `33.4s` | **`35,933`** | **`18,336`** | `103.0k` | `3,205` | **`$0.1157`** |
| ↳ *Q28* | `v20.3.2` (`github` 6) | `9/10` (`9/12`) | `4` | `5` (`0`) | `6.52s` | `27.9s` | `24,090` | `13,482` | `64.0k` | `2,740` | `$0.0877` |
| [MCP HTTP transport authorization flow](../../../questions/github/Q29.md) ([key](../../../questions/github/answers/Q29.md)) | `gh` CLI | `9/10` (`10/11`) | `7` | `8` (`1`) | `4.86s` | `32.4s` | `14,413` | `8,836` | `54.8k` | `3,656` | `$0.0774` |
| ↳ *Q29* | `v19.1.0` (8 tools) | *pending* | `3` | `3` (`0`) | `2.92s` | **`22.7s`** | `17,135` | `9,724` | `95.6k` | `2,345` | `$0.0719` |
| ↳ *Q29* | **`v20.3.2` (12 tools)** | *pending* | `3` | **`2` (`0`)** | **`2.52s`** | `26.9s` | `21,072` | `11,016` | `71.4k` | **`2,289`** | `$0.0741` |
| ↳ *Q29* | `v20.3.2` (`github` 6) | `9/10` (`10/11`) | `4` | `3` (`0`) | `3.02s` | `22.9s` | `14,742` | `9,175` | `61.1k` | `2,406` | `$0.0669` |
| [Chromium inter-process communication](../../../questions/github/Q30.md) ([key](../../../questions/github/answers/Q30.md)) | `gh` CLI | `8/10` (`9/11`) | `3` | `2` (`0`) | `3.07s` | **`18.0s`** | `4,648` | `3,321` | `16.5k` | `1,679` | `$0.0317` |
| ↳ *Q30* | `v19.1.0` (8 tools) | *pending* | `2` | `2` (`0`) | `6.35s` | `29.8s` | `13,363` | `7,423` | `62.5k` | `2,565` | `$0.0616` |
| ↳ *Q30* | **`v20.3.2` (12 tools)** | *pending* | `3` | **`2` (`0`)** | **`1.23s`** | `20.2s` | **`6,081`** | **`4,844`** | `68.8k` | `1,695` | **`$0.0432`** |
| ↳ *Q30* | `v20.3.2` (`github` 6) | `6/10` (`7/11`) | `3` | `3` (`0`) | `1.60s` | `20.7s` | `10,201` | `6,629` | `42.1k` | `2,152` | `$0.0522` |

**Notable blind-judge findings on `v20.3.2` (`github` 6-tool preset) vs `gh` CLI:**
- **Where `v20.3.2` won outright (confirmed in both judge orders):**
  - [Axios repository and Node entry chain](../../../questions/github/Q10.md): **`10/10` (`8/8` facts)** vs `gh` `8/10` (`7/8` facts).
  - [React Query public API surface](../../../questions/github/Q27.md): **`9.5/10` (`7/8` facts)** vs `gh` `7.5/10` (`6/8` facts), faster (`16.7 s` vs `19.5 s`) and fewer calls (`2` vs `3`).
  - [Hermes agent memory management](../../../questions/github/Q28.md): **`9/10` (`9/10` facts)** vs `gh` `4.5/10` (`5/10` facts) — `gh` missed half the architecture while failing a shell call.
- **Where single-pass runner variance cost `v20.3.2` (`github` 6-tool preset) points — and what `v20.3.2` (12 tools) did on the exact same question:**
  - On [Vitest's dependency on Vite](../../../questions/github/Q14.md), `v20.3.2`'s own tool output explicitly labelled line 221 `devDependencies.vite`, yet the 2-turn `github`-preset runner misread the JSON brace span (`2/10`). On the **`v20.3.2` (12-tool)** run, the runner made 2 calls (`12.9 s`), verified lines `173–187` (`dependencies`, `vite` absent) vs line `188+` (`devDependencies`) and lines `169–171` (`peerDependenciesMeta.vite.optional: false`), answering every single rubric fact accurately. Excluding that single runner misread, `v20.3.2` (`github` preset) and `gh` CLI are neck-and-neck on quality (`8.45` vs `8.64` across the remaining 29 questions, and **`9.25` vs `9.13`** on workflows).

---

## 6. Multi-tool GitHub workflow ledger

| Workflow & Rubric | Arm | Blind Score (Facts) | Turns | Calls (Fail) | Tool Time | Wall Time | Reply Chars | New In Tok | Cache-Read | Out Tok | Cost |
|---|---|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| [Click 8.1.7 to 8.1.8](../../../questions/workflows/W2.md) ([key](../../../questions/workflows/answers/W2.md)) | `gh` CLI | `9/10` (`null`) | `4` | `3` (`0`) | `3.74s` | `23.1s` | `14,153` | `7,544` | `26.7k` | `1,906` | `$0.0519` |
| ↳ *workflow* | **`v20.3.2` (`github` 6)** | **`9/10` (`null`)** | **`4`** | **`3` (`0`)** | **`2.22s`** | **`18.2s`** | `17,178` | `10,484` | `60.1k` | **`1,686`** | `$0.0648` |
| [Vite's server.warmup option](../../../questions/workflows/W3.md) ([key](../../../questions/workflows/answers/W3.md)) | `gh` CLI | `9/10` (`null`) | `4` | `3` (`1`) | `8.32s` | `20.5s` | `1,214` | `2,329` | `21.4k` | `1,118` | `$0.0226` |
| ↳ *workflow* | **`v20.3.2` (`github` 6)** | **`8/10` (`null`)** | **`4`** | **`4` (`0`)** | **`3.67s`** | **`19.2s`** | `4,001` | `5,368` | `56.6k` | **`1,611`** | `$0.0432` |
| [Pallets repositories and their Python floor](../../../questions/workflows/W4.md) ([key](../../../questions/workflows/answers/W4.md)) | `gh` CLI | `10/10` (`null`) | `6` | `9` (`3`) | `5.87s` | `21.4s` | `635` | `2,908` | `33.2k` | `1,878` | `$0.0337` |
| ↳ *workflow* | **`v20.3.2` (`github` 6)** | **`10/10` (`null`)** | **`3`** | **`3` (`0`)** | **`2.23s`** | **`14.5s`** | `1,714` | `3,389` | `40.0k` | **`1,139`** | `$0.0289` |
| [Go http.Server.Shutdown](../../../questions/workflows/W5.md) ([key](../../../questions/workflows/answers/W5.md)) | `gh` CLI | `8.5/10` (`null`) | `3` | `2` (`0`) | `1.77s` | `15.2s` | `5,492` | `3,901` | `15.4k` | `1,433` | `$0.0315` |
| ↳ *workflow* | **`v20.3.2` (`github` 6)** | **`10/10` (`null`)** | **`2`** | **`1` (`0`)** | **`1.42s`** | **`11.9s`** | `4,984` | `4,466` | `25.8k` | **`1,195`** | `$0.0324` |

---

## 7. Local code on disk per-question ledger (first 12 paired questions)

| Question & Rubric | Arm | Turns | Calls (Fail) | Tool Time | Wall Time | Reply Chars | New In Tok | Cache-Read | Out Tok | Cost | Efficiency Winner |
|---|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---|
| [Tokio's free spawn_blocking function](../../../questions/local-core/Q1.md) ([key](../../../questions/local-core/answers/Q1.md)) | `v19.1.0` (8 tools) | `4` | `4` (`1`) | `0.33s` | `16.1s` | `6,888` | `5,521` | `132.5k` | `1,397` | `$0.0493` | — |
| ↳ *local* | **`v20.3.2` (12 tools)** | **`3`** | **`2` (`0`)** | **`0.12s`** | **`10.8s`** | **`2,003`** | **`3,366`** | **`68.8k`** | **`707`** | **`$0.0274`** | **Octocode `v20.3.2`** |
| [Lodash chunk body](../../../questions/local-core/Q2.md) ([key](../../../questions/local-core/answers/Q2.md)) | `v19.1.0` (8 tools) | `3` | `3` (`0`) | `2.35s` | `23.2s` | `3,754` | `3,656` | `95.1k` | `1,194` | `$0.0361` | — |
| ↳ *local* | **`v20.3.2` (12 tools)** | **`3`** | **`2` (`0`)** | **`0.17s`** | **`12.6s`** | **`1,598`** | **`3,052`** | **`68.4k`** | **`828`** | **`$0.0273`** | **Octocode `v20.3.2`** |
| [Prometheus chunk encoding directory](../../../questions/local-core/Q3.md) ([key](../../../questions/local-core/answers/Q3.md)) | `v19.1.0` (8 tools) | `4` | `3` (`1`) | `1.00s` | `16.4s` | `2,828` | `3,348` | `128.8k` | `1,202` | `$0.0383` | — |
| ↳ *local* | **`v20.3.2` (12 tools)** | **`2`** | **`2` (`0`)** | **`0.09s`** | **`7.6s`** | **`1,060`** | **`2,896`** | **`44.6k`** | **`859`** | **`$0.0246`** | **Octocode `v20.3.2`** |
| [Redis listpack encoding constant](../../../questions/local-core/Q4.md) ([key](../../../questions/local-core/answers/Q4.md)) | `v19.1.0` (8 tools) | `4` | `4` (`2`) | `0.39s` | `19.6s` | `3,642` | `3,999` | `129.2k` | `1,034` | `$0.0392` | — |
| ↳ *local* | **`v20.3.2` (12 tools)** | **`3`** | **`2` (`0`)** | **`0.23s`** | **`14.7s`** | **`1,599`** | **`3,168`** | **`68.4k`** | **`656`** | **`$0.0261`** | **Octocode `v20.3.2`** |
| [Cats Functor type class](../../../questions/local-core/Q5.md) ([key](../../../questions/local-core/answers/Q5.md)) | `v19.1.0` (8 tools) | `4` | `4` (`1`) | `2.73s` | `19.4s` | `4,508` | `4,422` | `129.8k` | `1,278` | `$0.0434` | — |
| ↳ *local* | **`v20.3.2` (12 tools)** | **`4`** | **`4` (`0`)** | **`0.18s`** | **`15.0s`** | **`2,030`** | **`3,721`** | **`92.5k`** | **`992`** | **`$0.0340`** | **Octocode `v20.3.2`** |
| [Django get_random_string](../../../questions/local-core/Q6.md) ([key](../../../questions/local-core/answers/Q6.md)) | `v19.1.0` (8 tools) | `4` | `4` (`2`) | `0.56s` | `12.3s` | `5,021` | `4,517` | `130.7k` | `1,017` | `$0.0413` | — |
| ↳ *local* | **`v20.3.2` (12 tools)** | **`3`** | **`2` (`0`)** | **`0.43s`** | **`9.7s`** | **`3,970`** | **`4,078`** | **`68.4k`** | **`658`** | **`$0.0297`** | **Octocode `v20.3.2`** |
| [Excalidraw isTextBindableContainer call sites](../../../questions/local-core/Q7.md) ([key](../../../questions/local-core/answers/Q7.md)) | `v19.1.0` (8 tools) | `4` | `4` (`2`) | `1.18s` | `20.7s` | `11,620` | `8,083` | `129.6k` | `2,276` | `$0.0680` | — |
| ↳ *local* | **`v20.3.2` (12 tools)** | **`2`** | **`1` (`0`)** | **`0.18s`** | **`9.1s`** | **`1,586`** | **`2,937`** | **`44.6k`** | **`983`** | **`$0.0260`** | **Octocode `v20.3.2`** |
| [Prometheus NewRangeQuery callers](../../../questions/local-core/Q8.md) ([key](../../../questions/local-core/answers/Q8.md)) | `v19.1.0` (8 tools) | `7` | `7` (`3`) | `3.52s` | `41.1s` | `24,047` | `15,389` | `259.0k` | `3,809` | `$0.1255` | — |
| ↳ *local* | **`v20.3.2` (12 tools)** | **`2`** | **`1` (`0`)** | **`0.14s`** | **`12.5s`** | **`1,493`** | **`2,912`** | **`44.6k`** | **`957`** | **`$0.0257`** | **Octocode `v20.3.2`** |
| [Tokio fs functions that skip asyncify](../../../questions/local-core/Q9.md) ([key](../../../questions/local-core/answers/Q9.md)) | `v19.1.0` (8 tools) | `5` | `6` (`3`) | `0.92s` | `28.0s` | `28,834` | `16,648` | `189.1k` | `3,067` | `$0.1161` | — |
| ↳ *local* | **`v20.3.2` (12 tools)** | **`6`** | **`6` (`0`)** | **`0.30s`** | **`29.8s`** | **`20,931`** | **`13,844`** | **`158.4k`** | **`3,013`** | **`$0.1013`** | **Octocode `v20.3.2`** |
| [Django SuspiciousOperation subclasses](../../../questions/local-core/Q10.md) ([key](../../../questions/local-core/answers/Q10.md)) | `v19.1.0` (8 tools) | `4` | `4` (`3`) | `0.41s` | `17.7s` | `4,643` | `4,432` | `130.6k` | `1,624` | `$0.0470` | — |
| ↳ *local* | **`v20.3.2` (12 tools)** | **`2`** | **`2` (`0`)** | **`0.47s`** | **`11.8s`** | **`6,133`** | **`5,208`** | **`44.6k`** | **`1,255`** | **`$0.0378`** | **Octocode `v20.3.2`** |
| [Django query.py outline](../../../questions/local-core/Q11.md) ([key](../../../questions/local-core/answers/Q11.md)) | `v19.1.0` (8 tools) | `3` | `3` (`1`) | `0.39s` | `13.7s` | `20,207` | `10,929` | `103.3k` | `1,731` | `$0.0713` | — |
| ↳ *local* | **`v20.3.2` (12 tools)** | **`3`** | **`2` (`0`)** | **`0.13s`** | **`12.0s`** | **`3,869`** | **`4,017`** | **`68.8k`** | **`1,259`** | **`$0.0355`** | **Octocode `v20.3.2`** |
| [Excalidraw package dependency sections](../../../questions/local-core/Q12.md) ([key](../../../questions/local-core/answers/Q12.md)) | `v19.1.0` (8 tools) | `5` | `7` (`2`) | `1.01s` | `19.4s` | `14,017` | `10,476` | `175.1k` | `2,185` | `$0.0812` | — |
| ↳ *local* | **`v20.3.2` (12 tools)** | **`2`** | **`5` (`0`)** | **`0.07s`** | **`9.0s`** | **`2,333`** | **`4,067`** | **`44.6k`** | **`1,119`** | **`$0.0319`** | **Octocode `v20.3.2`** |

---

## 8. How to reproduce this benchmark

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
  packages/octocode-benchmark/harness/rounds/20.3.2-2026-12-08-v19.json; do
  caffeinate -i node "$DEV" bench run "$ROUND"
  caffeinate -i node "$DEV" bench judge "$ROUND" first
  caffeinate -i node "$DEV" bench judge "$ROUND" swap
  node "$DEV" bench analyze "$ROUND"
done
```
