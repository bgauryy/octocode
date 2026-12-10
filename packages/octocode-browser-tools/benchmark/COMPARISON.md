# Benchmark comparison: `@octocodeai/octocode-browser-tools` vs `@playwright/mcp`

Empirical evaluation of **`@octocodeai/octocode-browser-tools`** against **`@playwright/mcp`** on Google Chrome `158` across the **17-scenario benchmark suite** ([standardized questions & rerun kit](QUESTIONS.md): **11 deterministic local web apps** in [site.mjs](site.mjs) + **6 live production websites**: `nodejs.org`, `react.dev`, `quotes.toscrape.com`, `en.wikipedia.org` / `wikidata.org`, `262.ecma-international.org/15.0/`, and `books.toscrape.com`), metered over stdio JSON-RPC by [mcp-driver.mjs](mcp-driver.mjs).

## TL;DR

| Pillar | `@octocodeai/octocode-browser-tools` | `@playwright/mcp` | Takeaway |
|---|---|---|---|
| **Quality** | **`170/170`** (17q) · **`34/34`** (core, `+WebMCP`) · **`70/70`** (`flash`) · **`10/10`** wire | `170/170` (17q) · `33/34` (core) · `70/70` (`flash`) · `9/10` wire | **Octocode** (`100%` + WebMCP) |
| **Tokens** | Core: **`176.8k`** excl. cache / **`1.53M`** cached · Flash: **`440.0k`** / **`2.26M`** · Wire: **`12.4k`** | Core: `219.8k` / `1.78M` · Flash: `505.3k` / `3.11M` · Wire: `886.8k` | **`-19.6%`** core & **`-12.9%`** flash excl. cache; **`71.5x`** smaller wire\* |
| **Time** | Core: **`61.3 s`** MCP / **`24.4 m`** wall · Flash: **`336 ms`**/call · Wire: **`11.4 s`** (`15` calls) | Core: `220.7 s` MCP / `34.6 m` wall · Flash: `656 ms`/call · Wire: `15.8 s` (`32` calls) | **`3.60x`** faster MCP, **`-29.5%`** wall (`7/8`), **`2.14x`** faster/call (`flash`) |
| **Safety** | **`0`** unsafe host JS · **`0`** Chrome leaks · **`0`** core disk `Read`s (`1` `flash`) | `37` unsafe host JS (`82%` of 17q) · `3` Chrome leaks · `17` core `Read`s (`30` `flash`) | **`100%`** sandboxed, **`0`** leaks |

*\*On the 17-scenario Sonnet suite, Playwright uses fewer tokens/wall (`252.1k` vs `410.0k` excl. cache, `630 s` vs `842 s`) only by running `37` unsandboxed `browser_run_code_unsafe` scripts.*

```text
Octocode Browser Tools vs @playwright/mcp (Chrome 158)

Core Correctness (8q)     Octocode   ██████████████████████  34/34    (100% · +WebMCP)
(higher is better)        Playwright █████████████████████░  33/34    (97% · no WebMCP)

Full Correctness (17q)    Octocode   ██████████████████████ 170/170   (100% · 17/17 sandboxed)
(higher is better)        Playwright ██████████████████████ 170/170   (100% · 3/17 sandboxed)

Unsafe Host JS (17q)      Octocode   ░░░░░░░░░░░░░░░░░░░░░░   0       (0 escapes)
(lower is better)         Playwright ██████████████████████  37       (82.4% of scenarios)

Leaked Chrome Procs       Octocode   ░░░░░░░░░░░░░░░░░░░░░░   0       (100% clean)
(lower is better)         Playwright ██████████████████████   3

Off-Wire Disk Reads (8q)  Octocode   ░░░░░░░░░░░░░░░░░░░░░░   0       (pure MCP; 1 vs 30 on flash)
(lower is better)         Playwright ██████████████████████  17       (283.3 KB .yml dumps)

Core MCP Exec Time (8q)   Octocode   ██████░░░░░░░░░░░░░░░░  61.3 s   (3.60x faster)
(lower is better)         Playwright ██████████████████████ 220.7 s

Core Wall Time (8q)       Octocode   ███████████████░░░░░░░  24.4 m   (-29.5% · 7/8 faster)
(lower is better)         Playwright ██████████████████████  34.6 m

Flash Per-Call Latency    Octocode   ███████████░░░░░░░░░░░ 336 ms    (1.95x agg · 2.14x geomean)
(lower is better)         Playwright ██████████████████████ 656 ms

Core Tokens Excl. Cache   Octocode   ██████████████████░░░░ 176.8k    (-19.6% · cached: 1.53M, -14.3%)
(new + output, 8q)        Playwright ██████████████████████ 219.8k    (cached: 1.78M)

Flash Tokens Excl. Cache  Octocode   ███████████████████░░░ 440.0k    (-12.9% · cached: 2.26M, -27.4%)
(new + output, 7q)        Playwright ██████████████████████ 505.3k    (cached: 3.11M)

Full 17q Excl. Cache*     Playwright ██████████████░░░░░░░░ 252.1k    (37 unsafe host JS calls)
(new + output, 17q)       Octocode   ██████████████████████ 410.0k    (0 unsafe · 100% sandboxed)

Wire Suite MCP Calls      Octocode   ██████████░░░░░░░░░░░░  15       (2.1x fewer · 10/10 pass)
(10 challenges, lower)    Playwright ██████████████████████  32       (9/10 pass · 7 unsafe)

Wire Suite Payload (tok)  Octocode   ▏░░░░░░░░░░░░░░░░░░░░░  12.4k    (71.5x smaller)
(10 challenges, lower)    Playwright ██████████████████████ 886.8k

Connect tools/list Schema Octocode   █████████████████████░   5.07k   (15 tools · -4.3% vs PW 0.0.86)
(lower is better)         Playwright ██████████████████████   5.30k   (25 tools)
```
*\*On the 17-scenario Sonnet suite, Playwright's lower turn/token count comes from `37` unsandboxed `browser_run_code_unsafe` host JS scripts.*

---

## Executive summary: quality, speed, and tokens (including cached)

`Billed-Equiv Tokens` weights multi-turn usage at standard prompt-caching rates: $\text{Uncached Input} + 0.1 \times \text{Cache-Read} + 3 \times \text{Output}$.

| Pillar · Metric | Core 8-scenario frontier (`Octo` vs `PW`) | Full 17-scenario `claude-sonnet-5-5` (`Octo` vs `PW`) | 7-scenario `flash` (`Octo` vs `PW`) | Winner |
| --- | --- | --- | --- | --- |
| **Quality · Checks passed** | **`34 / 34` (`100%`)** vs `33 / 34` (`97%`) | **`170 / 170`** vs **`170 / 170`** | **`70 / 70`** vs `70 / 70` | **Octocode** (`+WebMCP`) |
| **Quality · Safe runs (`0` unsafe JS)** | **`8 / 8` (`0`)** vs `3 / 8` (`10` unsafe) | **`17 / 17` (`0`)** vs `3 / 17` (`37` unsafe) | **`7 / 7` (`0`)** vs `3 / 7` (`6` unsafe) | **Octocode** (`0` escapes) |
| **Quality · Leaked Chrome / disk `Read`s** _(lower)_ | **`0` `Read`s** vs `17` (`283.3 KB`) | **`0` leaks** vs `3` Chrome leaks | **`1` `Read`** vs `30` `Read`s | **Octocode** (`100%` clean) |
| **Speed · Browser / MCP exec** _(lower)_ | **`61.3 s`** vs `220.7 s` (**`3.60x`**) | **`1,211` vs `1,379 ms`/call** (`0.629x` med · `9/17` total) | **`27.9 s` (`336 ms`)** vs `42.6 s` (`656 ms`) | **Octocode** (`3.60x` · `2.14x`/call) |
| **Speed · Wall time & turns** _(lower)_ | **`24.4m` (`95`)** vs `34.6m` (`110`) | `842.1 s` (`209`) vs **`629.6 s` (`160`)** _(with `37` `unsafe`)_ | `515 s` (**`99`**) vs **`509 s`** (`117`) | **Split** (`-29.5%` declarative; PW using `unsafe`) |
| **Tokens · Total minus cache (`new + out`)** _(lower)_ | **`176,778`** vs `219,844` (**`-19.6%`**) | `410,015` vs **`252,050`** _(PW `37` `unsafe`)_ | **`439,988`** vs `505,268` (**`-12.9%`**) | **Octocode** on declarative MCP |
| **Tokens · Uncached input** _(lower)_ | **`142,165`** vs `179,437` (**`-20.8%`**) | `334,987` vs **`203,152`** _(PW `37` `unsafe`)_ | **`382,264`** vs `457,095` (**`-16.4%`**) | **Octocode** on declarative MCP |
| **Tokens · Cached `cache_read`** _(lower)_ | **`1.53M`** vs `1.78M` (**`-14.3%`**) | `3.91M` vs **`1.93M`** (Octo won source-map & 7.5 MB spec) | **`2.26M`** vs `3.11M` (**`-27.4%`**) | **Octocode** (`-256k` to `-851k`) |
| **Tokens · Billed / list cost** _(lower)_ | **`398,850`** vs `479,100` (**`-16.8%`**) | `$2.4805` vs **`$1.4943`** (Octo won `react.dev` & 7.5 MB spec) | **`781,390`** vs `912,630` (**`-14.4%`**) | **Octocode** on declarative MCP |
| **Tokens · Tool + disk payload** _(lower)_ | **`55,228` tok** vs `116,773` tok | `420.9k` JSON vs **`355.1k`** YAML chars | `query` vs `.yml` dumps | **Octocode** (`2.11x` with disk `Read`s) |

Why **`cache_read` tokens drop by `256k`–`851k` tokens** on declarative MCP runs: `@playwright/mcp` writes `.playwright-mcp/page-*.yml` ARIA dumps (`240.9 KB` on the 320-link DOM table scenario alone) to disk that the agent must `Read` into conversation history; every subsequent turn re-reads those large snapshots from prompt cache across `10`–`22` turns. Octocode's `SNAPSHOT_OUTLINE` and server-side `query` keep snapshots bounded (`<= 6 KB` inline), shrinking both uncached intake and every turn's cached prefix.

---

## 1. Core 8-scenario frontier run (`16` cold unlabeled sessions, `2026-11-30`)

- **Setup:** Isolated headless Chrome per session (`--port 9411..9418` on `@octocodeai/octocode-browser-tools@0.1.0`; `--headless --isolated` on `@playwright/mcp@0.0.77` in [site.mjs](site.mjs) + live sites), `0` preloaded skills, `0` repository reads, unlabeled directories.
- **Token model:** Exact JSON-RPC wire chars ([mcp-driver.mjs](mcp-driver.mjs)), exact off-wire host `Read` bytes, and exact assistant `output` chars from subagent `.jsonl` transcripts (`chars / 4`), with turn-by-turn prefix accumulation for `Cache-Read`.

### Per-scenario winner summary

| Scenario | Quality Winner | Speed Winner | Tokens Winner | Overall Winner |
| --- | --- | --- | --- | --- |
| **Checkout + `nth` + `iframe` + upload + CSV** | **Octocode** (`0` vs `1` unsafe, `0` vs `6` `Read`s) | **Split** (Octo `178s` vs `181s` wall; PW `3.5s` vs `5.4s` MCP) | **Playwright** (`38.1k` vs `47.9k`) | **Split** |
| **Heavy DOM (`320` links) + `120`-row 4-page table** | **Octocode** (`0` vs `4` disk `Read`s) | **Octocode** (`124s` vs `150s` wall, `8` vs `10` turns) | **Octocode** (`41.6k` vs `111.6k` · `2.68x` cheaper) | **Octocode** |
| **Minified crash + VLQ source map + redacted `503`** | **Tie** (`5/5`, `0` unsafe, key redacted) | **Playwright** (`2.5s` vs `4.2s` MCP, `179s` vs `182s` wall) | **Playwright** (`33.5k` vs `50.4k`) | **Playwright** |
| **Prerender + closed Shadow + WebMCP + `30 s` clock** | **Octocode** (`4/4` + WebMCP vs `3/4` + `2×90s` hang) | **Octocode** (`1.8s` vs `183.1s` MCP · **`101.7x` faster**) | **Octocode** (`36.1k` vs `55.0k` · `-59%` cached) | **Octocode** |
| **`14,000 px` full-page PNG + JS & CSS coverage** | **Octocode** (`0` vs `3` unsafe, vision-safe tiles) | **Octocode** (`2.2s` vs `3.5s` MCP, `149s` vs `203s` wall) | **Octocode** (`40.3k` vs `48.3k`) | **Octocode** |
| **Live `nodejs.org`: `v26.13.1` + `⌘K` + CDP metrics** | **Octocode** (`0` vs `1` unsafe, `0` vs `2` `Read`s) | **Octocode** (`4.5s` vs `5.3s` MCP, `184s` vs `223s` wall) | **Octocode** (`57.1k` vs `75.9k` · `-33%` cached) | **Octocode** |
| **Live `react.dev`: Dark mode + `useOptimistic` + AX/JS** | **Octocode** (`0` vs `3` unsafe) | **Octocode** (`252s` vs `425s` wall · `-41%`) | **Playwright** (`70.4k` vs `76.7k`) | **Octocode** |
| **`5,000`-row virtualized grid + async combobox** | **Octocode** (`0` vs `2` disk `Read`s) | **Split** (Octo `260s` vs `277s` wall & `12` vs `14` turns; PW MCP) | **Split** (Octo `-3%` cached; PW `-5%` billed) | **Split** |

### Full session ledger (core 8-scenario suite)

| Scenario | Arm | Quality | Turns | MCP (`+Read`) | Unsafe | MCP Exec (`ms`) | Wall (`s`) | Uncached In Tok | Cache-Read Tok | Output Tok | Billed-Equiv Tok | Winner |
| --- | --- | --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | --- |
| **Checkout & tax iframe** | Playwright | `5/5` | `13` | `11` (`+6R`) | `1` | **`3,518`** | `180.7` | **`11,629`** | **`147,798`** | **`3,913`** | **`38,148`** | Split (Tokens/MCP) |
| **Checkout & tax iframe** | **Octocode** | **`5/5`** | `13` | **`11` (`+0R`)** | **`0`** | `5,397` | **`178.1`** | `16,022` | `193,650` | `4,158` | `47,861` | **Split (Safe/Wall)** |
| **Heavy DOM & 4-page table** | Playwright | `5/5` | `10` | **`5` (`+4R`)** | `0` | `2,377` | `150.3` | `69,573` | `349,295` | **`2,356`** | `111,571` | — |
| **Heavy DOM & 4-page table** | **Octocode** | **`5/5`** | **`8`** | `10` (`+0R`) | **`0`** | **`2,322`** | **`124.4`** | **`19,322`** | **`123,180`** | `3,322` | **`41,606`** | **Octocode** |
| **Minified crash & source map** | Playwright | `5/5` | **`9`** | **`11` (`+1R`)** | `0` | **`2,530`** | **`178.7`** | **`10,836`** | **`96,689`** | **`4,343`** | **`33,534`** | **Playwright** |
| **Minified crash & source map** | **Octocode** | **`5/5`** | `14` | `18` (`+0R`) | **`0`** | `4,180` | `181.7` | `15,808` | `210,263` | `4,521` | `50,397` | — |
| **Shadow DOM, WebMCP & clock** | Playwright | `3/4`\* | `22` | `12` (`+2R`) | `2` | `183,137` | `441.9` | **`10,740`** | `267,296` | `5,847` | `55,011` | — |
| **Shadow DOM, WebMCP & clock** | **Octocode** | **`4/4`** | **`8`** | **`6` (`+0R`)** | **`0`** | **`1,800`** | **`137.1`** | `16,064` | **`110,452`** | **`2,985`** | **`36,064`** | **Octocode** |
| **14,000 px PNG & coverage** | Playwright | `5/5` | `11` | **`8` (`+0R`)** | `3` | `3,451` | `202.5` | **`13,751`** | **`147,015`** | `6,603` | `48,262` | — |
| **14,000 px PNG & coverage** | **Octocode** | **`5/5`** | `11` | `12` (`+0R`) | **`0`** | **`2,200`** | **`148.5`** | `15,133` | `153,729` | **`3,281`** | **`40,349`** | **Octocode** |
| **Live `nodejs.org`** | Playwright | `4/4` | `14` | `10` (`+2R`) | `1` | `5,273` | `222.6` | `32,892` | `321,082` | **`3,618`** | `75,854` | — |
| **Live `nodejs.org`** | **Octocode** | **`4/4`** | **`12`** | **`10` (`+0R`)** | **`0`** | **`4,450`** | **`183.5`** | **`20,987`** | **`216,043`** | `4,833` | **`57,090`** | **Octocode** |
| **Live `react.dev`** | Playwright | `4/4` | `17` | **`14` (`+0R`)** | `3` | **`10,082`** | `424.6` | **`16,117`** | **`269,611`** | `9,104` | **`70,390`** | — |
| **Live `react.dev`** | **Octocode** | **`4/4`** | `17` | `25` (`+0R`) | **`0`** | `15,730` | **`251.8`** | `23,151` | `341,490` | **`6,454`** | `76,662` | **Octocode (Safe/Wall)** |
| **5,000-row virtual grid** | Playwright | `2/2` | `14` | `11` (`+2R`) | `0` | **`10,284`** | `276.6` | **`13,899`** | `185,620` | **`4,623`** | **`46,330`** | Split (MCP/Billed) |
| **5,000-row virtual grid** | **Octocode** | **`2/2`** | **`12`** | **`10` (`+0R`)** | **`0`** | `25,259` | **`259.9`** | `15,678` | **`179,659`** | `5,059` | `48,821` | **Split (Wall/Turns/Cached)** |
| **Total** | **Playwright** | `33/34` | `110` | `82` (`+17R`) | `10` | `220,652` | `2,077.9` | `179,437` | `1,784,406` | `40,407` | `479,100` | — |
| **Total** | **Octocode** | **`34/34`** | **`95`** | **`102` (`+0R`)** | **`0`** | **`61,338`** | **`1,465.0`** | **`142,165`** | **`1,528,466`** | **`34,613`** | **`398,850`** | **Octocode** |

_\*On the WebMCP & virtual-clock scenario, `@playwright/mcp` did not discover or call the WebMCP tool (`vault_audit_seal` → `null`) and hung for two `90,000 ms` RPC timeouts when enabling `Emulation.setVirtualTimePolicy` inside `browser_run_code_unsafe`. On Octocode, `8` recoverable cold-agent errors occurred across `102` calls (`3` `< 2 ms` `schema { topic }` enum guesses, `1` `query` retry, and `4` `8,000 ms` off-screen virtual-row / dialog waits)._

---

## 2. Full 17-scenario sequential `claude-sonnet-5-5` run (`34` `--restricted` sessions + post-fix verification)

- **Host & runner:** Claude Code `v2.1.332`, **`claude-sonnet-5-5`** (`--restricted --setting-sources "" --disable-slash-commands --strict-mcp-config --no-chrome --no-session-persistence --tools Read`), serialized strictly **one trial at a time** (alternating arm order, zero concurrent browser/CPU contention, `0` preloaded skills, `0` source reads, warm `system + tools` prompt cache verified across all `34` runs) against `@playwright/mcp@0.0.86` (`25` tools).
- **Overfitting check:** `0 / 23` scenario-specific URLs, SKUs, tokens, or domains present in `chromeInstructions`, `chromeCommands`, or `chromeSchemaTopics`.
- **Trade-off disclosure per [METHOD.md](../../octocode-benchmark/METHOD.md):** When `browser_run_code_unsafe` is exposed, `claude-sonnet-5-5` treats `@playwright/mcp` as an unsandboxed Node.js REPL — collapsing multi-step browser loops and `50`-page crawls into inline `async (page) => { ... }` host scripts (`37` `unsafe` calls across `14 / 17` scenarios, plus `3` leaked headless Chrome processes). On the `3` zero-`unsafe` scenarios (SPA/OOPIF, Wikipedia/Wikidata, and 7.5 MB ECMAScript), Octocode won turns on `2 / 3` and also won turns on source-map triage (`5` vs `10`) and 4-style pagination (`11` vs `13`).
- **Post-fix verification:** Fixing three general engine issues surfaced by transcripts (`evaluate` `step.timeoutMs` propagation, port-selection banner stderr filtering, and W3C `<label for>` / `<input opacity:0>` hit-testing) cut turns on those 4 scenarios by **`23.0%` (`61 → 47`)** and MCP calls by **`24.1%` (`54 → 41`)** (checkout/tax iframe: `19 → 12` turns, `$0.2001 → $0.1135`; `quotes.toscrape`: `9 → 7` turns; Wikipedia/Wikidata: `26 → 22` turns; `books.toscrape`: `7 → 6` turns, `0` errors).

| Scenario (`local` = `site.mjs`, `live` = production web) | Arm | Score | Turns | MCP (`+File`) | Failed | Unsafe Calls | MCP Exec (`ms`) | `ms` / Call | Wall (`s`) | Uncached In | Cache Read | Out Tok | Cost (`$`) | Leak |
| --- | --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| **Checkout + `nth` + `iframe` + upload + CSV** (`local`) | Playwright | `10/10` | **`16`** | **`14` (`+1`)** | `0` | `1` (`unsafe`) | **`4,144`** | **`296`** | **`24.5s`** | **`17,786`** | **`109,207`** | **`1,647`** | **`$0.0985`** | `0` |
| **Checkout + `nth` + `iframe` + upload + CSV** (`local`) | **Octocode** | **`10/10`** | `19` | `15` (`+3`) | `2` | **`0`** | `7,332` | `489` | `52.7s` | `31,821` | `296,284` | `4,320` | `$0.2001` | **`0`** |
| **Heavy DOM (`320` links) + `120`-row 4-page table** (`local`) | Playwright | `10/10` | **`5`** | **`4` (`+0`)** | `0` | `1` (`unsafe`) | **`2,849`** | `712` | **`20.3s`** | **`6,785`** | **`58,243`** | **`1,931`** | **`$0.0523`** | `0` |
| **Heavy DOM (`320` links) + `120`-row 4-page table** (`local`) | **Octocode** | **`10/10`** | `6` | `5` (`+0`) | `0` | **`0`** | `3,155` | **`631`** | `23.8s` | `10,784` | `95,347` | `2,653` | `$0.0792` | **`0`** |
| **Minified bundle + VLQ source map + `503` API** (`local`) | Playwright | `10/10` | `10` | `9` (`+0`) | `0` | `1` (`unsafe`) | **`5,404`** | **`600`** | `31.0s` | **`7,362`** | `87,488` | `2,689` | **`$0.0651`** | `1` |
| **Minified bundle + VLQ source map + `503` API** (`local`) | **Octocode** | **`10/10`** | **`5`** | **`3` (`+1`)** | `0` | **`0`** | `6,052` | `2,017` | **`27.6s`** | `11,284` | **`80,152`** | **`2,121`** | `$0.0743` | **`0`** |
| **Speculation prerender + closed Shadow + WebMCP + `30s` clock** (`local`) | Playwright | `10/10`\* | **`8`** | **`7` (`+0`)** | `0` | `2` (`unsafe`) | `2,787` | `398` | `23.9s` | **`6,244`** | **`73,486`** | `2,155` | **`$0.0539`** | `0` |
| **Speculation prerender + closed Shadow + WebMCP + `30s` clock** (`local`) | **Octocode** | **`10/10`** | `9` | `8` (`+0`) | `1` | **`0`** | **`2,003`** | **`250`** | **`23.4s`** | `15,745` | `112,350` | **`2,146`** | `$0.0956` | **`0`** |
| **`14,000 px` full-page shot + JS/CSS byte coverage** (`local`) | Playwright | `10/10` | **`6`** | **`3` (`+1`)** | `0` | `1` (`unsafe`) | `4,380` | `1,460` | **`25.6s`** | **`7,786`** | **`52,220`** | **`2,612`** | **`$0.0625`** | `0` |
| **`14,000 px` full-page shot + JS/CSS byte coverage** (`local`) | **Octocode** | **`10/10`** | `13` | `8` (`+2`) | `0` | **`0`** | **`2,407`** | **`301`** | `30.8s` | `13,935` | `123,581` | `3,235` | `$0.1004` | **`0`** |
| **Live `nodejs.org`: Download + Search + CDP metrics** (`live`) | Playwright | `10/10` | **`7`** | **`6` (`+0`)** | `1` | `4` (`unsafe`) | `17,120` | `2,853` | **`44.5s`** | **`10,069`** | **`92,716`** | **`3,335`** | **`$0.0829`** | `0` |
| **Live `nodejs.org`: Download + Search + CDP metrics** (`live`) | **Octocode** | **`10/10`** | `9` | `8` (`+0`) | **`0`** | **`0`** | **`16,112`** | **`2,014`** | `44.8s` | `13,649` | `122,261` | `3,561` | `$0.1024` | **`0`** |
| **Live `react.dev`: Theme + Search + AX & JS coverage** (`live`) | Playwright | `10/10` | **`5`** | **`4` (`+0`)** | `0` | `4` (`unsafe`) | `22,540` | `5,635` | `60.9s` | **`11,649`** | **`67,364`** | `5,302` | `$0.1063` | `0` |
| **Live `react.dev`: Theme + Search + AX & JS coverage** (`live`) | **Octocode** | **`10/10`** | `9` | `8` (`+0`) | `1` | **`0`** | **`18,649`** | **`2,331`** | **`49.3s`** | `12,765` | `117,599` | **`4,068`** | **`$0.1035`** | **`0`** |
| **Virtualized `5,000`-SKU combobox + pooled grid** (`local`) | Playwright | `10/10` | **`6`** | **`5` (`+0`)** | `0` | `3` (`unsafe`) | `12,006` | `2,401` | `34.8s` | **`11,483`** | **`81,895`** | **`2,435`** | **`$0.0784`** | `1` |
| **Virtualized `5,000`-SKU combobox + pooled grid** (`local`) | **Octocode** | **`10/10`** | `7` | `6` (`+0`) | `0` | **`0`** | **`7,530`** | **`1,255`** | **`34.3s`** | `12,633` | `118,395` | `2,950` | `$0.0918` | **`0`** |
| **Kanban drag + dual-thumb slider + right-click submenu** (`local`) | Playwright | `10/10` | **`13`** | **`12` (`+0`)** | `0` | `2` (`unsafe`) | **`5,090`** | **`424`** | **`28.5s`** | **`13,168`** | **`149,009`** | **`2,344`** | **`$0.0910`** | `1` |
| **Kanban drag + dual-thumb slider + right-click submenu** (`local`) | **Octocode** | **`10/10`** | `21` | `14` (`+6`) | `1` | **`0`** | `13,331` | `952` | `64.3s` | `31,795` | `526,078` | `5,075` | `$0.2305` | **`0`** |
| **SPA tabs + OAuth child window + OOPIF + prompt injection** (`local`) | Playwright | `10/10` | `21` | `20` (`+0`) | `0` | `0` | **`5,121`** | **`256`** | **`42.3s`** | **`10,758`** | **`325,087`** | **`2,808`** | **`$0.1035`** | `0` |
| **SPA tabs + OAuth child window + OOPIF + prompt injection** (`local`) | **Octocode** | **`10/10`** | **`20`** | **`19` (`+0`)** | `0` | **`0`** | `12,126` | `638` | `61.4s` | `26,975` | `372,135` | `5,482` | `$0.1999` | **`0`** |
| **Live `quotes.toscrape`: cascading select + scroll + clock** (`live`) | Playwright | `10/10` | **`5`** | **`4` (`+0`)** | `0` | `3` (`unsafe`) | **`21,627`** | `5,407` | **`41.4s`** | **`6,905`** | **`61,838`** | **`2,338`** | **`$0.0572`** | `0` |
| **Live `quotes.toscrape`: cascading select + scroll + clock** (`live`) | **Octocode** | **`10/10`** | `9` | `8` (`+0`) | `2` | **`0`** | `23,877` | **`2,985`** | `57.3s` | `15,592` | `164,227` | `4,555` | `$0.1243` | **`0`** |
| **Live `wikipedia.org` -> `de` -> `wikidata.org` + Back** (`live`) | Playwright | `10/10` | **`22`** | **`21` (`+0`)** | `1` | `0` | **`12,162`** | **`579`** | **`42.1s`** | **`11,982`** | **`260,635`** | **`2,752`** | **`$0.1014`** | `0` |
| **Live `wikipedia.org` -> `de` -> `wikidata.org` + Back** (`live`) | **Octocode** | **`10/10`** | `26` | `25` (`+0`) | `6` | **`0`** | `47,176` | `1,887` | `116.4s` | `30,239` | `681,954` | `7,824` | `$0.2673` | **`0`** |
| **Huge `1.6 MB` / `61,500`-element catalog + nested Shadow** (`local`) | Playwright | `10/10` | **`5`** | **`4` (`+0`)** | `0` | `3` (`unsafe`) | **`8,941`** | `2,235` | **`35.5s`** | `32,000` | **`68,506`** | **`3,384`** | **`$0.1687`** | `0` |
| **Huge `1.6 MB` / `61,500`-element catalog + nested Shadow** (`local`) | **Octocode** | **`10/10`** | `16` | `14` (`+1`) | `2` | **`0`** | `14,098` | **`1,007`** | `64.8s` | **`28,152`** | `295,444` | `6,372` | `$0.2058` | **`0`** |
| **All `4` pagination styles (`412` + `143` + `171` + `240` rows)** (`local`) | Playwright | `10/10` | `13` | `12` (`+0`) | `0` | `7` (`unsafe`) | `18,575` | `1,548` | `60.0s` | **`19,676`** | **`182,508`** | **`5,288`** | **`$0.1498`** | `0` |
| **All `4` pagination styles (`412` + `143` + `171` + `240` rows)** (`local`) | **Octocode** | **`10/10`** | **`11`** | **`10` (`+0`)** | `0` | **`0`** | **`14,100`** | **`1,410`** | **`59.1s`** | `27,397` | `262,784` | `5,875` | `$0.1946` | **`0`** |
| **All `12` `isTrusted` input-event stations** (`local`) | Playwright | `10/10` | **`7`** | **`6` (`+0`)** | `1` | `4` (`unsafe`) | `10,764` | `1,794` | **`38.4s`** | **`10,635`** | **`97,980`** | **`3,447`** | **`$0.0868`** | `0` |
| **All `12` `isTrusted` input-event stations** (`local`) | **Octocode** | **`10/10`** | `16` | `13` (`+2`) | `1` | **`0`** | **`8,001`** | **`615`** | `66.5s` | `28,819` | `341,059` | `8,095` | `$0.2303` | **`0`** |
| **Live ECMAScript 2024 `7.5 MB` / `190,700` elements** (`live`) | Playwright | `10/10` | `9` | `8` (`+0`) | `0` | `0` | `24,900` | `3,113` | `48.1s` | `13,729` | `143,497` | **`2,622`** | `$0.0954` | `0` |
| **Live ECMAScript 2024 `7.5 MB` / `190,700` elements** (`live`) | **Octocode** | **`10/10`** | **`6`** | **`5` (`+0`)** | `0` | **`0`** | **`5,913`** | **`1,183`** | **`31.6s`** | **`12,252`** | **`98,886`** | `3,211` | **`$0.0910`** | **`0`** |
| **Live `books.toscrape` `50` pages / `1,000` books** (`live`) | Playwright | `10/10` | **`2`** | **`1` (`+0`)** | `0` | `1` (`unsafe`) | `14,628` | `14,628` | **`27.5s`** | **`5,135`** | **`21,274`** | **`1,809`** | **`$0.0407`** | `0` |
| **Live `books.toscrape` `50` pages / `1,000` books** (`live`) | **Octocode** | **`10/10`** | `7` | `6` (`+0`) | `1` | **`0`** | **`10,102`** | **`1,684`** | `34.1s` | `11,150` | `101,486` | `3,485` | `$0.0896` | **`0`** |

_\*On the WebMCP & virtual-clock scenario, `@playwright/mcp` did not enable Chrome's `WebMCP` feature flag (`0` live tools exposed; `vault_audit_seal` read from `<script>` source), whereas Octocode launched Chrome with `--enable-features=WebMCP` and invoked `vault_audit_seal` over CDP (`SEAL-INTACT-158`)._

### Aggregate totals, paired geometric means & 95% bootstrap CIs (`Octocode / Playwright`, `17` scenarios, `seed = 20261130`)

| Metric | `@playwright/mcp` (`17` scenarios) | `@octocodeai/octocode-browser-tools` (`17` scenarios) | Paired Geomean (`95%` CI) | Median (`Min`–`Max`) | Scenario Wins (`Octo / PW / Tie`) | Notes & Leave-Top-Out |
| --- | ---: | ---: | ---: | ---: | ---: | --- |
| **Factual Correctness** | **`170 / 170` (`100%`)** | **`170 / 170` (`100%`)** | **`1.000x`** | `1.000x` | `0 / 0 / 17` | Tied at ceiling across all `17` scenarios (`85 / 85` facts) |
| **Safe Sandboxed Scenarios (`0` `unsafe`)** | `3 / 17` (`37` `unsafe` calls) | **`17 / 17` (`0` `unsafe` calls)** | **Octocode** | — | **`14 / 0 / 3`** | Playwright used `browser_run_code_unsafe` on `82.4%` of scenarios |
| **Leaked Chrome Processes** | `3` | **`0`** | **Octocode** | — | **`3 / 0 / 14`** | `0` stray headless browsers across all `17` Octocode runs |
| **Per-Call Engine Latency (`ms/call`)** | `1,379 ms` (`193.0s` / `140`) | **`1,211 ms`** (`212.0s` / `175`) | **`0.740x`** (`[0.470x, 1.158x]`) | **`0.629x`** (`0.115x`–`3.360x`) | **`12 / 5 / 0`** | Leaving out the 50-page crawl outlier (`33.0%` PW): geomean **`0.832x`** |
| **Total Browser/MCP Exec (`mcpExecMs`)** | **`193,038 ms`** | `211,964 ms` | `1.030x` (`[0.758x, 1.401x]`) | **`0.941x`** (`0.237x`–`3.879x`) | **`9 / 8 / 0`** | Leaving out cross-origin Wikipedia (`22.3%` Octo): **geomean `0.948x`** |
| **MCP Wire Payload (`arg + result` chars)** | **`355,063`** | `420,850` | `1.253x` (`[0.873x, 1.729x]`) | `1.244x` (`0.199x`–`3.223x`) | `6 / 11 / 0` | Format note: Octocode returns structured JSON envelopes; PW returns prose/YAML |
| **LLM Turns (cold `claude-sonnet-5-5`)** | **`160`** | `209` | `1.374x` (`[1.084x, 1.749x]`) | `1.200x` (`0.500x`–`3.500x`) | `4 / 13 / 0` | PW collapsed steps into `37` `browser_run_code_unsafe` scripts |
| **Uncached Input Tokens** | **`203,152`** | `334,987` | `1.685x` (`[1.411x, 1.997x]`) | `1.789x` (`0.880x`–`2.710x`) | `2 / 15 / 0` | Octo won `1.6 MB` catalog & `7.5 MB` ECMAScript spec |
| **Provider Cost (`claude-sonnet-5-5` list)** | **`$1.4943`** | `$2.4805` | `1.616x` (`[1.376x, 1.890x]`) | `1.608x` (`0.953x`–`2.654x`) | `2 / 15 / 0` | Octocode won `react.dev` (`$0.1035` vs `$0.1063`) & ECMAScript (`$0.0910` vs `$0.0954`) |
| **End-to-End Wall Time** | **`629.6 s`** | `842.1 s` | `1.281x` (`[1.071x, 1.543x]`) | `1.203x` (`0.657x`–`2.763x`) | `6 / 11 / 0` | Octo won 6 scenarios; ex-Wikipedia geomean `1.220x` |

---

## 3. Native-MCP `flash` 7-scenario run (exact provider API token headers)

Run cold on Google Chrome `158` (`flash` / `gemini-4-hydrogen-tiered-high`, `0` skills) against `@playwright/mcp@0.0.86` (`25` tools) with exact provider `usage` headers (`uncached_input`, `cache_read`, `output`):

| Scenario | Arm | Score (`Depth`) | Turns | MCP (`+File`) | Unsafe | MCP Exec (`ms`) | Wall (`s`) | Uncached In Tok | Cache-Read Tok | Output Tok | Billed-Equiv Tok | Winner |
| --- | --- | --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | --- |
| **Checkout & tax iframe** | Playwright | `10/10` (`5/5`) | `22` | `15` (`+6`) | `0` | `5,425` | **`104`** | `74,576` | `533,380` | `9,182` | `155,460` | — |
| **Checkout & tax iframe** | **Octocode** | **`10/10` (`5/5`)** | **`17`** | **`13` (`+1`)** | **`0`** | **`4,683`** | `107` | **`60,110`** | **`399,789`** | **`9,028`** | **`127,173`** | **Octocode** |
| **Heavy DOM & 4-page table** | Playwright | `10/10` (`5/5`) | `13` | `5` (`+5`) | `0` | `3,666` | **`40`** | `78,064` | `525,038` | **`3,529`** | `141,155` | — |
| **Heavy DOM & 4-page table** | **Octocode** | **`10/10` (`5/5`)** | **`11`** | **`7` (`+0`)** | **`0`** | **`2,069`** | `45` | **`45,431`** | **`208,659`** | `5,802` | **`83,703`** | **Octocode** |
| **Minified crash & source map** | Playwright | `10/10` (`5/5`) | **`14`** | `10` (`+4`) | `0` | `4,801` | **`55`** | **`54,429`** | **`305,629`** | **`5,596`** | **`101,780`** | **Playwright (Tokens/Wall)** |
| **Minified crash & source map** | **Octocode** | **`10/10` (`5/5`)** | `16` | **`10` (`+0`)** | **`0`** | **`2,329`** | `79` | `62,565` | `362,731` | `10,058` | `129,012` | Split (`2.06x` MCP) |
| **Shadow DOM, WebMCP & clock** | Playwright | `10/10` (`4/5`) | **`14`** | **`9` (`+3`)** | `1` | **`4,809`** | **`61`** | **`51,406`** | **`276,443`** | **`5,080`** | **`94,290`** | **Playwright (`unsafe`)** |
| **Shadow DOM, WebMCP & clock** | **Octocode** | **`10/10` (`5/5`)** | `15` | `14` (`+0`) | **`0`** | `7,665` | `79` | `59,168` | `345,205` | `8,212` | `118,325` | Split (Safe `5/5`) |
| **14,000 px PNG & coverage** | Playwright | `10/10` (`5/5`) | `14` | `6` (`+1`) | `3` | `6,271` | `77` | `57,115` | `338,025` | `9,150` | `118,368` | — |
| **14,000 px PNG & coverage** | **Octocode** | **`10/10` (`5/5`)** | **`9`** | `11` (`+0`) | **`0`** | **`1,852`** | **`46`** | **`39,908`** | **`169,045`** | **`5,632`** | **`73,709`** | **Octocode** |
| **Live `nodejs.org`** | Playwright | `10/10` (`5/5`) | `19` | `9` (`+5`) | `1` | `6,529` | **`74`** | `67,138` | `513,989` | **`5,633`** | **`135,436`** | — |
| **Live `nodejs.org`** | **Octocode** | **`10/10` (`5/5`)** | **`17`** | `14` (`+0`) | **`0`** | **`4,262`** | `86` | **`61,278`** | **`462,391`** | `10,121` | `137,880` | **Octocode (Safe/MCP/In)** |
| **Live `react.dev`** | Playwright | `10/10` (`5/5`) | `21` | `11` (`+6`) | `1` | `11,121` | `98` | `74,367` | `617,652` | `10,003` | `166,141` | — |
| **Live `react.dev`** | **Octocode** | **`10/10` (`5/5`)** | **`14`** | **`14` (`+0`)** | **`0`** | **`5,062`** | **`73`** | **`53,804`** | **`311,711`** | **`8,871`** | **`111,588`** | **Octocode** |
| **Total** | **Playwright** | `70/70` (`34/35`) | `117` | `65` (`+30`) | `6` | `42,622` | **`509`** | `457,095` | `3,110,156` | **`48,173`** | `912,630` | — |
| **Total** | **Octocode** | **`70/70` (`35/35`)** | **`99`** | **`83` (`+1`)** | **`0`** | **`27,922`** | `515` | **`382,264`** | **`2,259,531`** | `57,724` | **`781,390`** | **Octocode** |

---

## 4. Served MCP surface on connect

| MCP server | Tools enabled | `tools/list` JSON Schema | `initialize` instructions | Total connect wire | Winner / trade-off |
| --- | ---: | ---: | ---: | ---: | --- |
| **Octocode Browser Tools (`0.2.0` unified)** | **`15` (`100%`)** | **`20,277` chars (`5,070` tok)** | `5,785` chars (`1,447` tok) | `26,062` chars (`6,516` tok) | **Octocode on schema vs `0.0.86`** (`-4.3%` schema, `-550` tok vs `0.1.0`) |
| **Octocode Browser Tools (`0.1.0` benchmarked)** | `15` (`100%`) | `20,831` chars (`5,208` tok) | `7,431` chars (`1,858` tok) | `28,262` (`7,066` tok) | Version used in the LLM rounds above |
| **`@playwright/mcp` (`0.0.77`)** | `23` | `17,418` chars (`4,355` tok) | `0` chars (`0` tok) | **`17,418` (`4,355` tok)** | **Playwright `0.0.77` on connect wire** (`0` instructions; needs `unsafe` for CDP) |
| **`@playwright/mcp` (`0.0.86`)** | `25` | `21,199` chars (`5,300` tok) | `0` chars (`0` tok) | `21,199` (`5,300` tok) | Larger `tools/list` schema than Octocode (`5,300` vs `5,070` tok) |

---

## 5. Engine & harness improvements verified across rounds

| Area (`src/` owner) | Bottleneck exposed | General fix |
| --- | --- | --- |
| **`evaluate` `step.timeoutMs` propagation (`cdp-connection.mts`, `browser-execute.mts`, `plan-protocol-ops.mts`)** | `{ op: "evaluate", timeoutMs: 90000 }` clamped at `8,000 ms` on long crawls | Propagates per-step `timeoutMs` through `target.send` and `connectCDP` (`0` err, `-22.5%` cost on 50-page crawl; `9 → 7` turns on `quotes.toscrape`) |
| **Port-selection banner noise filtering (`src/invocation.ts`)** | `[CDP_CLI] No port given:` on stderr masked `flow.failure` `[POLICY]` causes | Filters port banners before `failureCause` extraction (checkout/tax iframe turns `19 → 12`, `-43.3%` cost) |
| **W3C `<label for>` ↔ `<input opacity:0>` hit-testing (`dom-actionability.mts`, `dom-page-scripts.mts`, `dom-pointer.mts`)** | Wikipedia `#p-lang-btn` checkbox-hack failed `isVisible` / `coveredBy` | Treats associated `.control` / `.labels` as the same hit target (Wikipedia/Wikidata turns `26 → 22`, `-20%` calls) |
| **Scrolled hit-testing (`dom-pointer.mts`)** | Below-fold hit-tests lacked `Page.getLayoutMetrics` scroll offsets | Applies layout scroll offsets (4-page table `mcpExecMs`: `19.0 s → 2.1–2.3 s`, `0` errors) |
| **`SNAPSHOT_OUTLINE` & `6 KB` inline cap (`page-snapshot.mts`, `capture-result.mts`)** | `320`-link sidebars bloated `cache_read`; `66`-ref `react.dev` split across pages | Emits 1-line region outlines on large pages; keeps snapshots `<= 6 KB` (`<= 90` refs) inline |
| **Redacted `4xx`/`5xx` + ECMA-426 source maps (`live-har-monitor.mts`, `sourcemap-resolver.mts`)** | URL query API keys risked leaking and needed manual VLQ scripts | `observe.network` redacts query secrets/auth headers and maps minified stacks to `.ts:line` |
| **Built-in `coverage` summary (`coverage-check.mts`)** | Cold models wrote custom `Profiler`/`CSS` scripts | `check { recipe: "coverage" }` computes `percentUnused` and `[METRIC] COVERAGE_TOP` |
| **WebMCP + prerender swap rebinding (`webmcp-tools.mts`, `target-events.mts`)** | Prerender activations orphaned root CDP sessions; WebMCP tools were hidden | Rebinds root session across prerender swaps; surfaces WebMCP tools in `open`/`run`/`snapshot` |
| **Trusted input & `wait` parity (`dom-pointer.mts`, `plan-page-ops.mts`, `chromePlan.ts`)** | Interactive scenarios needed `rightclick`, `holdMs`, `ContextMenu`, attr `extract`, and awaited Promises | Native support in `run` and top-level `wait` with `0` synthetic untrusted events |
| **Multi-daemon port isolation (`benchmark/mcp-driver.mjs`)** | Concurrent `octocode` daemons collided on port `9222` | Isolates per-daemon `--port` (`connection.port`) and dynamically resolves `@playwright/mcp` |

---

## 6. Choosing the right browser MCP

| Workload | Winner | Reason |
| --- | --- | --- |
| **Sandboxed AI coding, live debugging, DevTools audits, WebMCP & personal-Chrome tasks** | **`@octocodeai/octocode-browser-tools`** | **Quality & safety:** `170/170` across the 17-scenario suite & `34/34` (`+WebMCP`), **`17/17` sandboxed (`0` vs `37` `unsafe` escapes, `0` vs `3` leaked Chrome processes)**, `0` off-wire disk reads on the core frontier suite (`1` vs `30` on `flash`). **Speed:** `3.60x` faster MCP execution & `-29.5%` wall time on the core suite, `0.63x` median per-call latency across all 17 scenarios, `2.14x` geomean (`1.95x` agg.)/call on `flash`. **Tokens:** `16.4%`–`20.8%` fewer uncached input tokens, `14.3%`–`27.4%` fewer cached re-read tokens (`256k`–`851k` saved), and `14.4%`–`16.8%` lower billed token cost on declarative MCP runs. |
| **Headless Linux/Windows WebKit or unsandboxed inline Node.js scripting** | **`@playwright/mcp`** | Supports headless WebKit across Linux/Windows/macOS, and when unsandboxed `browser_run_code_unsafe` host execution is acceptable, frontier models can collapse multi-step browser loops into inline Playwright scripts. |
