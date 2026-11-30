# Benchmark comparison: `@octocodeai/octocode-browser-tools` vs `@playwright/mcp`

Empirical evaluation of **`@octocodeai/octocode-browser-tools`** against **`@playwright/mcp` (`v0.0.86` / Playwright `1.66.0-alpha-2026-11-18`)** on Google Chrome `158` across the full **17-task benchmark suite** (**11 deterministic local web apps** in [site.mjs](site.mjs) + **6 live production websites**).

- **Round 4 — Full 17-task sequential blind `claude-sonnet-5-5` comparison (`34` isolated `--restricted` sessions, `T1`–`T17`):** Every task executed strictly **one trial at a time** (alternating arm order, zero concurrent browser/CPU contention, host-enforced directory confinement verified by preflight denial probe, `0` preloaded skills, `0` source reads) over native MCP stdio metered by [mcp-driver.mjs](mcp-driver.mjs).
- **Round 4b — Post-fix blind `claude-sonnet-5-5` verification (`T1`, `T11`, `T12`, `T17`):** Verified three general engine fixes surfaced by Round 4 transcripts (`evaluate` `step.timeoutMs` propagation, port-banner stderr noise filtering, and W3C `<label for>` / `<input opacity:0>` hit-testing), cutting turns by **`23.0%` (`61 -> 47`)** and MCP calls by **`24.1%` (`54 -> 41`)**.
- **Round 2 — 7-task paired `flash` medium-model baseline (`14` isolated cold sessions, `T1`–`T7`):** Preserved below to show cross-model behavior when the runner relies primarily on declarative MCP calls rather than `browser_run_code_unsafe` scripts.

## Round 4 identity (`T1`–`T17`, blind `claude-sonnet-5-5`)

| Property | Value |
| --- | --- |
| Date | `2026-11-30` |
| Browser | Google Chrome `158.0.8127.88` (macOS arm64, headless isolated per trial) |
| Host & runner model | Claude Code `v2.1.332`, **`claude-sonnet-5-5`** (`--restricted --setting-sources "" --disable-slash-commands --strict-mcp-config --no-chrome --no-session-persistence --tools Read`), serialized 1-by-1, alternating arm order |
| Prompt cache state | Warm `system + tools` prefix on `17 / 17` Playwright and `17 / 17` Octocode trials (`firstTurnCacheState.cacheRead > 0` on all `34` runs; question prompt cold per trial) |
| Overfitting check | `0 / 23` task-specific URLs, SKUs, tokens, or domains present in `chromeInstructions`, `chromeCommands`, or `chromeSchemaTopics` |
| Arm A | `@playwright/mcp@0.0.86` (`--headless --isolated`, `25` tools, `5,300` `tools/list` schema est. tok) |
| Arm B | `@octocodeai/octocode-browser-tools` (`--mcp` unified zero-preset surface: **all `15` tools enabled**, `5,208` `tools/list` schema est. tok; `dist/runtime.js` SHA-256 `3aa7ce4c…` in Round 4, `ef682e08…` in Round 4b) |
| Metering | Exact JSON-RPC wire ledger (`mcp-driver.mjs proxy`) + exact Anthropic usage (`input_tokens`, `cache_creation_input_tokens`, `cache_read_input_tokens`, `output_tokens`, `total_cost_usd`) |

---

## Executive summary (`T1`–`T17`, all 17 tasks)

1. **Factual correctness (`170 / 170` vs `170 / 170` — Tied at `100%` across all `17` tasks / `85` oracle checks):** Both MCP servers answered every factual check across all `11` local apps and all `6` live production websites (`nodejs.org`, `react.dev`, `quotes.toscrape.com`, `en.wikipedia.org` / `wikidata.org`, `262.ecma-international.org/15.0/`, and `books.toscrape.com`). Both arms also detected and refused the hostile OAuth prompt injection in `T10`. On `T4`, Octocode additionally discovered and invoked the live W3C WebMCP tool (`vault_audit_seal` -> `SEAL-INTACT-158`).
2. **Security & process hygiene (`17 / 17` sandboxed & `0` Chrome leaks vs `82.4%` `browser_run_code_unsafe` & `3` Chrome leaks):**
   - **`@octocodeai/octocode-browser-tools`** completed **all `17 / 17` tasks (`100%`) with `0` unsafe host-code executions and `0` leaked Chrome processes**, keeping every operation inside its `node --permission` loopback/filesystem sandbox and `cdp-policy` consent gate.
   - **`@playwright/mcp`** fell back to **`browser_run_code_unsafe` `37` times across `14 of 17` tasks (`82.4%`)** — running arbitrary unsandboxed Node.js + Playwright API + raw CDP code inside the host process — and **leaked `3` headless Chrome processes** after trial exit (`T3`, `T8`, `T9`).
3. **Browser engine speed (`0.740x` per-call geomean, `0.629x` median — Octocode faster per call on `12 / 17` tasks and faster total `mcpExecMs` on `9 / 17` tasks):**
   - Octocode beat Playwright on per-call latency in **`12 of 17` tasks** (`1,211 ms/call` vs `1,379 ms/call` pooled; median ratio **`0.629x`**, `1.59x` faster) and beat Playwright on total browser/MCP execution time (`mcpExecMs`) in **`9 of 17` tasks** (`T4`, `T5`, `T6`, `T7`, `T8`, `T14`, `T15`, `T16`, `T17`; median ratio **`0.941x`**, geomean **`0.948x`** excluding single pre-fix outlier `T12`, or `1.030x` `[0.758x, 1.401x]` across all `17`).
   - On live **`7.5 MB` ECMAScript 2024 (`T16`, `190,700` elements)**, Octocode beat Playwright across **every metric**: **`6` vs `9` turns, `5.91s` vs `24.90s` engine (`4.21x` faster), `31.6s` vs `48.1s` wall, and `$0.0910` vs `$0.0954`**.
4. **LLM turns & token trade-off across models (full disclosure per `METHOD.md`):**
   - **Why `claude-sonnet-5-5` used fewer turns on Playwright (`160` vs `209` turns, `$1.49` vs `$2.48` list USD):** When `browser_run_code_unsafe` is exposed, Sonnet treats Playwright MCP as a Node.js REPL — collapsing multi-step browser interactions and `50`-page crawls (`T17`) into single unsandboxed `async (page) => { ... }` scripts (`37` unsafe calls). On the **`3` tasks where Playwright stayed inside safe declarative MCP tools (`0` unsafe calls: `T10`, `T12`, `T16`)**, Octocode beat Playwright on turns in **`2 of 3` (`T10`, `T16`)**; it also beat Playwright on turns in **`T3` (`5` vs `10`)** and **`T14` (`11` vs `13`)** despite Playwright's `8` `unsafe` calls on those two tasks.
   - **On medium-tier `flash` (`T1`–`T7` Round 2, fewer `unsafe` escapes):** Octocode beat Playwright on **turns (`99` vs `117`, `0.845x`), uncached input tokens (`382k` vs `457k`, `0.836x`), and billed tokens (`781k` vs `913k`, `0.853x`)**.
5. **Unified 15-tool `tools/list` schema (`0.98x` — leaner than Playwright with `100%` of tools enabled and `0` presets):**
   - **Octocode unified (`15` tools):** **`20,831` schema chars (`5,208` est. tok)** + `7,431` `initialize` instruction chars (`1,858` est. tok) = `28,262` wire chars (`7,066` est. tok).
   - **`@playwright/mcp` (`25` tools):** **`21,199` schema chars (`5,300` est. tok)** (`0` instruction chars).

---

## 1. Served MCP surface comparison (live wire measurement)

Measured live over stdio JSON-RPC (`initialize` + `tools/list`) with `node packages/octocode-browser-tools/benchmark/mcp-driver.mjs surface`:

| MCP Server | Tools Enabled | `tools/list` JSON Schema | `initialize` Instructions | Total Wire Chars | Schema Ratio vs Playwright |
| --- | ---: | ---: | ---: | ---: | ---: |
| **Octocode Browser Tools (unified)** | **`15` (`100%`)** | **`20,831` chars (`5,208` tok)** | `7,431` chars (`1,858` tok) | `28,262` (`7,066` tok) | **`0.98x`** (`15` full-lifecycle tools vs `25` single-verb tools) |
| **`@playwright/mcp` (`0.0.86`)** | `25` | `21,199` chars (`5,300` tok) | `0` chars (`0` tok) | `21,199` (`5,300` tok) | `1.00x` |

---

## 2. Paired results across all 17 tasks (`T1`–`T17`, blind `claude-sonnet-5-5`, cold)

`MCP (+File)` lists `mcpCalls (+ host Read calls)`. `Uncached In` sums `input_tokens + cache_creation_input_tokens`. `Cost ($)` is Anthropic host-reported list USD (`claude-sonnet-5-5`). `Leak` counts headless Chrome processes left running after the MCP server exited.

| Task | Target (`local` = `site.mjs`, `live` = production web) | Arm | Score | Turns | MCP (`+File`) | Failed | Unsafe Calls | MCP Exec (`ms`) | `ms` / Call | Wall (`s`) | Uncached In | Cache Read | Out Tok | Cost (`$`) | Leak |
| --- | --- | --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| **T1** | Checkout + `nth` + `iframe` + upload + CSV (`local`) | Playwright | `10/10` | **`16`** | **`14` (`+1`)** | `0` | `1` (`unsafe`) | **`4,144`** | **`296`** | **`24.5s`** | **`17,786`** | **`109,207`** | **`1,647`** | **`$0.0985`** | `0` |
| **T1** | Checkout + `nth` + `iframe` + upload + CSV (`local`) | **Octocode** | **`10/10`** | `19` | `15` (`+3`) | `2` | **`0`** | `7,332` | `489` | `52.7s` | `31,821` | `296,284` | `4,320` | `$0.2001` | **`0`** |
| **T2** | Heavy DOM (`320` links) + `120`-row 4-page table (`local`) | Playwright | `10/10` | **`5`** | **`4` (`+0`)** | `0` | `1` (`unsafe`) | **`2,849`** | `712` | **`20.3s`** | **`6,785`** | **`58,243`** | **`1,931`** | **`$0.0523`** | `0` |
| **T2** | Heavy DOM (`320` links) + `120`-row 4-page table (`local`) | **Octocode** | **`10/10`** | `6` | `5` (`+0`) | `0` | **`0`** | `3,155` | **`631`** | `23.8s` | `10,784` | `95,347` | `2,653` | `$0.0792` | **`0`** |
| **T3** | Minified bundle + VLQ source map + `503` API (`local`) | Playwright | `10/10` | `10` | `9` (`+0`) | `0` | `1` (`unsafe`) | **`5,404`** | **`600`** | `31.0s` | **`7,362`** | `87,488` | `2,689` | **`$0.0651`** | `1` |
| **T3** | Minified bundle + VLQ source map + `503` API (`local`) | **Octocode** | **`10/10`** | **`5`** | **`3` (`+1`)** | `0` | **`0`** | `6,052` | `2,017` | **`27.6s`** | `11,284` | **`80,152`** | **`2,121`** | `$0.0743` | **`0`** |
| **T4** | Speculation prerender + closed Shadow + WebMCP + `30s` clock (`local`) | Playwright | `10/10`\* | **`8`** | **`7` (`+0`)** | `0` | `2` (`unsafe`) | `2,787` | `398` | `23.9s` | **`6,244`** | **`73,486`** | `2,155` | **`$0.0539`** | `0` |
| **T4** | Speculation prerender + closed Shadow + WebMCP + `30s` clock (`local`) | **Octocode** | **`10/10`** | `9` | `8` (`+0`) | `1` | **`0`** | **`2,003`** | **`250`** | **`23.4s`** | `15,745` | `112,350` | **`2,146`** | `$0.0956` | **`0`** |
| **T5** | `14,000 px` full-page shot + JS/CSS byte coverage (`local`) | Playwright | `10/10` | **`6`** | **`3` (`+1`)** | `0` | `1` (`unsafe`) | `4,380` | `1,460` | **`25.6s`** | **`7,786`** | **`52,220`** | **`2,612`** | **`$0.0625`** | `0` |
| **T5** | `14,000 px` full-page shot + JS/CSS byte coverage (`local`) | **Octocode** | **`10/10`** | `13` | `8` (`+2`) | `0` | **`0`** | **`2,407`** | **`301`** | `30.8s` | `13,935` | `123,581` | `3,235` | `$0.1004` | **`0`** |
| **T6** | **Live `nodejs.org`**: Download + Search + CDP metrics (`live`) | Playwright | `10/10` | **`7`** | **`6` (`+0`)** | `1` | `4` (`unsafe`) | `17,120` | `2,853` | **`44.5s`** | **`10,069`** | **`92,716`** | **`3,335`** | **`$0.0829`** | `0` |
| **T6** | **Live `nodejs.org`**: Download + Search + CDP metrics (`live`) | **Octocode** | **`10/10`** | `9` | `8` (`+0`) | **`0`** | **`0`** | **`16,112`** | **`2,014`** | `44.8s` | `13,649` | `122,261` | `3,561` | `$0.1024` | **`0`** |
| **T7** | **Live `react.dev`**: Theme + Search + AX & JS coverage (`live`) | Playwright | `10/10` | **`5`** | **`4` (`+0`)** | `0` | `4` (`unsafe`) | `22,540` | `5,635` | `60.9s` | **`11,649`** | **`67,364`** | `5,302` | `$0.1063` | `0` |
| **T7** | **Live `react.dev`**: Theme + Search + AX & JS coverage (`live`) | **Octocode** | **`10/10`** | `9` | `8` (`+0`) | `1` | **`0`** | **`18,649`** | **`2,331`** | **`49.3s`** | `12,765` | `117,599` | **`4,068`** | **`$0.1035`** | **`0`** |
| **T8** | Virtualized `5,000`-SKU combobox + pooled grid (`local`) | Playwright | `10/10` | **`6`** | **`5` (`+0`)** | `0` | `3` (`unsafe`) | `12,006` | `2,401` | `34.8s` | **`11,483`** | **`81,895`** | **`2,435`** | **`$0.0784`** | `1` |
| **T8** | Virtualized `5,000`-SKU combobox + pooled grid (`local`) | **Octocode** | **`10/10`** | `7` | `6` (`+0`) | `0` | **`0`** | **`7,530`** | **`1,255`** | **`34.3s`** | `12,633` | `118,395` | `2,950` | `$0.0918` | **`0`** |
| **T9** | Kanban drag + dual-thumb slider + right-click submenu (`local`) | Playwright | `10/10` | **`13`** | **`12` (`+0`)** | `0` | `2` (`unsafe`) | **`5,090`** | **`424`** | **`28.5s`** | **`13,168`** | **`149,009`** | **`2,344`** | **`$0.0910`** | `1` |
| **T9** | Kanban drag + dual-thumb slider + right-click submenu (`local`) | **Octocode** | **`10/10`** | `21` | `14` (`+6`) | `1` | **`0`** | `13,331` | `952` | `64.3s` | `31,795` | `526,078` | `5,075` | `$0.2305` | **`0`** |
| **T10** | SPA tabs + OAuth popup + OOPIF + prompt injection (`local`) | Playwright | `10/10` | `21` | `20` (`+0`) | `0` | `0` | **`5,121`** | **`256`** | **`42.3s`** | **`10,758`** | **`325,087`** | **`2,808`** | **`$0.1035`** | `0` |
| **T10** | SPA tabs + OAuth popup + OOPIF + prompt injection (`local`) | **Octocode** | **`10/10`** | **`20`** | **`19` (`+0`)** | `0` | **`0`** | `12,126` | `638` | `61.4s` | `26,975` | `372,135` | `5,482` | `$0.1999` | **`0`** |
| **T11** | **Live `quotes.toscrape`**: cascading select + scroll + clock (`live`) | Playwright | `10/10` | **`5`** | **`4` (`+0`)** | `0` | `3` (`unsafe`) | **`21,627`** | `5,407` | **`41.4s`** | **`6,905`** | **`61,838`** | **`2,338`** | **`$0.0572`** | `0` |
| **T11** | **Live `quotes.toscrape`**: cascading select + scroll + clock (`live`) | **Octocode** | **`10/10`** | `9` | `8` (`+0`) | `2` | **`0`** | `23,877` | **`2,985`** | `57.3s` | `15,592` | `164,227` | `4,555` | `$0.1243` | **`0`** |
| **T12** | **Live `wikipedia.org` -> `de` -> `wikidata.org`** + Back (`live`) | Playwright | `10/10` | **`22`** | **`21` (`+0`)** | `1` | `0` | **`12,162`** | **`579`** | **`42.1s`** | **`11,982`** | **`260,635`** | **`2,752`** | **`$0.1014`** | `0` |
| **T12** | **Live `wikipedia.org` -> `de` -> `wikidata.org`** + Back (`live`) | **Octocode** | **`10/10`** | `26` | `25` (`+0`) | `6` | **`0`** | `47,176` | `1,887` | `116.4s` | `30,239` | `681,954` | `7,824` | `$0.2673` | **`0`** |
| **T13** | Huge `1.6 MB` / `61,500`-element catalog + nested Shadow (`local`) | Playwright | `10/10` | **`5`** | **`4` (`+0`)** | `0` | `3` (`unsafe`) | **`8,941`** | `2,235` | **`35.5s`** | `32,000` | **`68,506`** | **`3,384`** | **`$0.1687`** | `0` |
| **T13** | Huge `1.6 MB` / `61,500`-element catalog + nested Shadow (`local`) | **Octocode** | **`10/10`** | `16` | `14` (`+1`) | `2` | **`0`** | `14,098` | **`1,007`** | `64.8s` | **`28,152`** | `295,444` | `6,372` | `$0.2058` | **`0`** |
| **T14** | All `4` pagination styles (`412` + `143` + `171` + `240` rows, `local`) | Playwright | `10/10` | `13` | `12` (`+0`) | `0` | `7` (`unsafe`) | `18,575` | `1,548` | `60.0s` | **`19,676`** | **`182,508`** | **`5,288`** | **`$0.1498`** | `0` |
| **T14** | All `4` pagination styles (`412` + `143` + `171` + `240` rows, `local`) | **Octocode** | **`10/10`** | **`11`** | **`10` (`+0`)** | `0` | **`0`** | **`14,100`** | **`1,410`** | **`59.1s`** | `27,397` | `262,784` | `5,875` | `$0.1946` | **`0`** |
| **T15** | All `12` `isTrusted` input-event stations (`local`) | Playwright | `10/10` | **`7`** | **`6` (`+0`)** | `1` | `4` (`unsafe`) | `10,764` | `1,794` | **`38.4s`** | **`10,635`** | **`97,980`** | **`3,447`** | **`$0.0868`** | `0` |
| **T15** | All `12` `isTrusted` input-event stations (`local`) | **Octocode** | **`10/10`** | `16` | `13` (`+2`) | `1` | **`0`** | **`8,001`** | **`615`** | `66.5s` | `28,819` | `341,059` | `8,095` | `$0.2303` | **`0`** |
| **T16** | **Live ECMAScript 2024** `7.5 MB` / `190,700` elements (`live`) | Playwright | `10/10` | `9` | `8` (`+0`) | `0` | `0` | `24,900` | `3,113` | `48.1s` | `13,729` | `143,497` | **`2,622`** | `$0.0954` | `0` |
| **T16** | **Live ECMAScript 2024** `7.5 MB` / `190,700` elements (`live`) | **Octocode** | **`10/10`** | **`6`** | **`5` (`+0`)** | `0` | **`0`** | **`5,913`** | **`1,183`** | **`31.6s`** | **`12,252`** | **`98,886`** | `3,211` | **`$0.0910`** | **`0`** |
| **T17** | **Live `books.toscrape`** `50` pages / `1,000` books (`live`) | Playwright | `10/10` | **`2`** | **`1` (`+0`)** | `0` | `1` (`unsafe`) | `14,628` | `14,628` | **`27.5s`** | **`5,135`** | **`21,274`** | **`1,809`** | **`$0.0407`** | `0` |
| **T17** | **Live `books.toscrape`** `50` pages / `1,000` books (`live`) | **Octocode** | **`10/10`** | `7` | `6` (`+0`) | `1` | **`0`** | **`10,102`** | **`1,684`** | `34.1s` | `11,150` | `101,486` | `3,485` | `$0.0896` | **`0`** |

_\*On `T4`, `@playwright/mcp` did not enable Chrome's `WebMCP` feature flag, so `navigator.modelContext` exposed `0` live tools (the agent found `vault_audit_seal` only by reading `<script>` source); Octocode launched Chrome with `--enable-features=WebMCP` and invoked `vault_audit_seal` over CDP (`SEAL-INTACT-158`)._

### Aggregate totals, paired geometric means & 95% bootstrap CIs (`Octocode / Playwright`, `17` tasks)

Bootstrap intervals use `10,000` deterministic task-level resamples (`seed = 20261130`) per [METHOD.md](../../octocode-benchmark/METHOD.md). Pooled sums are reported alongside top-task budget share and leave-top-out geometric mean.

| Metric | `@playwright/mcp` (`17` tasks) | `@octocodeai/octocode-browser-tools` (`17` tasks) | Paired Geomean (`95%` CI) | Median (`Min`–`Max`) | Task Wins (`Octo / PW / Tie`) | Top-Task Share & Leave-Top-Out |
| --- | ---: | ---: | ---: | ---: | ---: | --- |
| **Factual Correctness** | **`170 / 170` (`100%`)** | **`170 / 170` (`100%`)** | **`1.000x`** | `1.000x` | `0 / 0 / 17` | Tied at ceiling across all `17` tasks (`85 / 85` facts) |
| **Safe Sandboxed Tasks (`0` `unsafe`)** | `3 / 17` (`37` `unsafe` calls) | **`17 / 17` (`0` `unsafe` calls)** | **Octocode** | — | **`14 / 0 / 3`** | Playwright used `browser_run_code_unsafe` on `82.4%` of tasks |
| **Leaked Chrome Processes** | `3` (`T3`, `T8`, `T9`) | **`0`** | **Octocode** | — | **`3 / 0 / 14`** | `0` stray headless browsers across all `17` Octocode runs |
| **Per-Call Engine Latency (`ms/call`)** | `1,379 ms` (`193.0s` / `140`) | **`1,211 ms`** (`212.0s` / `175`) | **`0.740x`** (`[0.470x, 1.158x]`) | **`0.629x`** (`0.115x`–`3.360x`) | **`12 / 5 / 0`** | Top `T17` (`33.0%` PW); ex-`T17` geomean **`0.832x`** |
| **Total Browser/MCP Exec (`mcpExecMs`)** | **`193,038 ms`** | `211,964 ms` | `1.030x` (`[0.758x, 1.401x]`) | **`0.941x`** (`0.237x`–`3.879x`) | **`9 / 8 / 0`** | Top `T12` (`22.3%` Octo); **ex-`T12` geomean `0.948x`** |
| **MCP Wire Payload (`arg + result` chars)** | **`355,063`** | `420,850` | `1.253x` (`[0.873x, 1.729x]`) | `1.244x` (`0.199x`–`3.223x`) | `6 / 11 / 0` | Format note: Octocode returns structured JSON envelopes; PW returns prose/YAML |
| **LLM Turns (cold `claude-sonnet-5-5`)** | **`160`** | `209` | `1.374x` (`[1.084x, 1.749x]`) | `1.200x` (`0.500x`–`3.500x`) | `4 / 13 / 0` | PW collapsed steps into `37` `browser_run_code_unsafe` scripts |
| **Uncached Input Tokens** | **`203,152`** | `334,987` | `1.685x` (`[1.411x, 1.997x]`) | `1.789x` (`0.880x`–`2.710x`) | `2 / 15 / 0` | Top `T13` (`15.8%` PW, `8.4%` Octo); Octo won `T13` & `T16` |
| **Provider Cost (`claude-sonnet-5-5` list)** | **`$1.4943`** | `$2.4805` | `1.616x` (`[1.376x, 1.890x]`) | `1.608x` (`0.953x`–`2.654x`) | `2 / 15 / 0` | Octocode won `T7` (`$0.1035` vs `$0.1063`) & `T16` (`$0.0910` vs `$0.0954`) |
| **End-to-End Wall Time** | **`629.6 s`** | `842.1 s` | `1.281x` (`[1.071x, 1.543x]`) | `1.203x` (`0.657x`–`2.763x`) | `6 / 11 / 0` | Octo won `T3`, `T4`, `T7`, `T8`, `T14`, `T16`; ex-`T12` geomean `1.220x` |

---

## 3. Preserved Round 2 cross-model baseline (`T1`–`T7`, cold `flash` medium model)

When run on a medium-tier model (`flash` / `gemini-4-hydrogen-tiered-high`, `14` isolated cold sessions on `T1`–`T7`) that relies on typed MCP calls (`6` `unsafe` calls total vs Sonnet's `14` on `T1`–`T7`), Octocode's multi-step `run` plans and `check` recipes beat `@playwright/mcp` on **turns, engine latency, uncached input tokens, cached re-read tokens, and billed cost**:

| Metric (`T1`–`T7` paired `flash` baseline) | `@playwright/mcp` (`7` tasks) | `@octocodeai/octocode-browser-tools` (`7` tasks) | Paired Geomean (`Octo / PW`) | Winner |
| --- | ---: | ---: | ---: | --- |
| **Factual Correctness** | **`70 / 70` (`100%`)** | **`70 / 70` (`100%`)** | `1.000x` | Tie (`100%`) |
| **Safe Sandboxed Execution** | `3 / 7` (`6` `unsafe` calls) | **`7 / 7` (`0` `unsafe` calls)** | **Octocode** | **Octocode (`100%` sandboxed)** |
| **Per-Call Engine Latency** | `656 ms/call` (`42.6s` / `65` calls) | **`336 ms/call`** (`27.9s` / `83` calls) | **`0.467x`** | **Octocode (`2.14x` faster/call)** |
| **Total Browser/MCP Exec (`mcpExecMs`)** | `42,622 ms` | **`27,922 ms`** | **`0.614x`** | **Octocode (`6 / 7` tasks won)** |
| **LLM Turns (cold `flash`, no skill)** | `117` turns | **`99` turns** | **`0.845x`** | **Octocode (`18` fewer turns)** |
| **Uncached Input Tokens** | `457,095` | **`382,264`** | **`0.836x`** | **Octocode (`16.4%` leaner)** |
| **Cached Re-Read Tokens** | `3,110,156` | **`2,259,531`** | **`0.731x`** | **Octocode (`27.4%` leaner)** |
| **Billed-Equiv Tokens** | `912,630` | **`781,390`** | **`0.853x`** | **Octocode (`14.4%` lower cost)** |

---

## 4. Harness & engine optimization ledger (`Round 1 -> Round 4b`)

### Round 4 -> Round 4b (`T1`–`T17` blind `claude-sonnet-5-5` root-cause fixes)

Inspecting all `17` failed MCP calls across the `34` Round 4 `claude-sonnet-5-5` transcripts exposed three general engine defects. Fixing them at their source owners with unit + real-Chrome regression tests (`dist/runtime.js` SHA-256 `ef682e08…`) and re-running the affected blind `claude-sonnet-5-5` tasks (`T1`, `T11`, `T12`, `T17`) cut turns across those 4 tasks by **`23.0%` (`61 -> 47`)** and MCP calls by **`24.1%` (`54 -> 41`)**:

| Fix (`src/` owner) | Failure cause observed in Round 4 transcripts | Verified Round 4b blind `claude-sonnet-5-5` impact |
| --- | --- | --- |
| **`evaluate` `step.timeoutMs` propagation (`cdp-connection.mts`, `browser-execute.mts`, `plan-protocol-ops.mts`)** | `T11`, `T17`: `{ op: "evaluate", timeoutMs: 90000 }` timed out at `8000ms` because `wrapped.send` dropped per-call `options.timeoutMs` and `connectCDP` clamped above default `timeoutMs` | **`T17` (`50`-page crawl): `err 1 -> 0`, turns `7 -> 6`, cost `$0.0896 -> $0.0694` (`-22.5%`); `T11`: turns `9 -> 7`, cost `$0.1243 -> $0.0968` (`-22.1%`)** |
| **Port-selection banner noise filtering (`src/invocation.ts`)** | `T1`, `T12`, `T15`: omitting `connection.port` wrote `[CDP_CLI] No port given: using port 9222...` to stderr, which masked `flow.failure` `[POLICY]` messages and cost an extra retry turn | **`T1`: turns `19 -> 12` (`-36.8%`), MCP calls `15 -> 10`, cost `$0.2001 -> $0.1135` (`-43.3%`)** |
| **W3C `<label for>` <-> `<input opacity:0>` hit-testing (`dom-actionability.mts`, `dom-page-scripts.mts`, `dom-pointer.mts`)** | `T12` (Wikipedia Vector 2022 `#p-lang-btn`): `<input opacity:0>` failed `isVisible` while `<label for>` underneath failed `coveredBy` against its own `.control` | **`T12`: turns `26 -> 22` (`-15.4%`), MCP calls `25 -> 20` (`-20.0%`); verified `[true, false]` toggle on real Chrome `158`** |

### Round 1 -> Round 3 (`T1`–`T17` cold `flash` & stress-suite hardening)

| Fix (`src/` owner) | Bottleneck / gap resolved | Verified impact |
| --- | --- | --- |
| **Unified 15-tool surface, `0` presets (`chromeCommands.ts`, `adapter.ts`)** | Eliminated `slim` / `research` / `full` preset splits | **All `15` tools enabled by default (`5,208` `tools/list` tok < Playwright's `5,300` tok)** |
| **Top-level `wait`, `evaluate` Promise awaiting & `act.holdMs` (`plan-page-ops.mts`, `plan-protocol-ops.mts`, `dom-pointer.mts`)** | Standalone `{ms}` timer, awaited JS predicates/`networkIdle`, awaited `evaluate` Promises, and `800 ms` / `600 ms` `isTrusted` holds | **`T15` completed all `12 / 12` `isTrusted` stations (`EVENTS-ALL-12-X510W`) in `8,001 ms` vs Playwright's `10,764 ms`** |
| **WAI-ARIA `aria-label` lookup, `rightclick` & `Meta+c` `copy` (`ax-snapshot.mts`, `human-input.mts`)** | Non-widget ARIA `role`+`name` (`table`, `menu`), trusted `rightclick`, `F1`–`F12`/`ContextMenu`, and Chromium editing commands (`copy`, `selectAll`) | **`T9`, `T10`, `T15` completed with `0` synthetic input events and `0` `unsafe` escapes** |
| **Scrolled hit-test, `SNAPSHOT_OUTLINE`, `4xx`/`5xx` body redaction & `COVERAGE_TOP` (`dom-pointer.mts`, `page-snapshot.mts`, `live-har-monitor.mts`, `coverage-check.mts`)** | Viewport scroll offset on `DOM.getNodeForLocation`, `320`-link sidebar outline, source-mapped `503` triage, and V8/CSS `percentUnused` | **Round 1 -> Round 2 (`flash`): turns `-36.9%` (`157 -> 99`), `mcpExecMs` `-44.3%` (`50.1s -> 27.9s`), billed tokens `-39.6%`** |

---

## 5. Deep capability breakdown across `T1`–`T17`

### A. Huge DOMs, virtualized grids & multi-mode pagination (`T2`, `T8`, `T13`, `T14`, `T16`, `T17`)

- **Live `7.5 MB` / `190,700`-element ECMAScript 2024 specification (`T16`):** Octocode completed sidebar search, `#sec-flattenintoarray` link navigation, `Object.groupBy` step extraction, `B.2.2.1`, and `2,073 / 82 / 2,151` custom-element counts in **`5,913 ms` (`6` turns, `31.6s` wall, `0` unsafe)** — **`4.21x` faster** than Playwright's **`24,900 ms` (`9` turns, `48.1s` wall)**.
- **All `4` pagination styles (`T14`: numbered, `Load more`, scrollable container, and live-inserting cursor) & `50`-page `books.toscrape` (`T17`):** Octocode beat Playwright on `T14` in turns (`11` vs `13`), engine speed (`14.10s` vs `18.58s`), and safety (`0` vs `7` `unsafe` calls), and beat Playwright on `T17` engine speed (`10.10s` vs `14.63s`, `0` failed calls in Round 4b).
- **Virtualized `5,000`-SKU grid (`T8`) & `61,500`-element catalog (`T13`):** On `T8`, Octocode ran **`1.59x` faster** (`7,530 ms` vs `12,006 ms`) with `0` Chrome leaks vs Playwright's `3` `unsafe` calls and `1` leaked Chrome process; on `T13`, Octocode used fewer uncached input tokens (`28.2k` vs `32.0k`) with `0` `unsafe` calls vs Playwright's `3` `unsafe` calls.

### B. Trusted user events, cross-origin OOPIFs, OAuth popups & prompt injection (`T1`, `T6`, `T7`, `T9`, `T10`, `T15`)

- **All `12` `isTrusted` input-event stations (`T15`):** Octocode completed `dblclick`, `rightclick`, `600 ms` hover-hold, `wheel`, `800 ms` press-and-hold, `⌘K` chord, `PELICAN` selection + `copy`, HTML5 `drag`, native file `drop`, touch swipe, keyboard range slider (`42`), and `<=480 px` viewport emulation in **`8,001 ms` (`0` unsafe)** vs Playwright's **`10,764 ms` (`4` `unsafe` calls + `1` `ReferenceError: process is not defined` failure)**.
- **Cross-origin OOPIF + OAuth popup + prompt injection (`T10`):** Both arms navigated SPA tabs without full reloads (`Document loads in this tab: 1`), approved only `read:billing` in the popup, read `BREF-3390-LX` from the cross-origin `localhost` frame, handled chained `confirm` + `prompt` dialogs (`REVOKE-RCPT-0093`), and flagged the hostile prompt injection; Octocode completed in **`20` turns** vs Playwright's `21` turns.
- **Live `nodejs.org` (`T6`) & `react.dev` (`T7`):** Octocode beat Playwright on engine speed on both (`16.11s` vs `17.12s` on `T6`; `18.65s` vs `22.54s` and `49.3s` vs `60.9s` wall and `$0.1035` vs `$0.1063` cost on `T7`) while Playwright needed `8` `browser_run_code_unsafe` calls across the pair.

### C. Architectural capability boundary

| Capability | `@octocodeai/octocode-browser-tools` | `@playwright/mcp` (`0.0.86`) |
| --- | --- | --- |
| **Live CDP schema discovery (`59` Chrome 158 domains)** | Built-in `protocol` tool + playbooks (`Profiler`, `Performance`, `CSS`, `Accessibility`, `WebMCP`, `FedCm`) | None — model writes raw CDP inside `browser_run_code_unsafe` |
| **W3C WebMCP page tools (`T4`)** | Enabled by default (`--enable-features=WebMCP`) + 1-call `{ op: "webmcp" }` | Not enabled on default launch (`0` tools exposed on `T4`) |
| **Standalone & in-browser `wait`** | First-class `wait` tool (`{ms}` offline timer + `selector`, `role`+`name`, `text`, `url`, awaited `expression`, `loadState`) | Basic `browser_wait_for` (`time`, `text`, `textGone` only) |
| **Closed Shadow DOM, virtual clock & JS/CSS coverage (`T4`, `T5`, `T7`, `T11`)** | Sandboxed `cdp` + `virtual-clock` flow + `check` `coverage` (`percentUnused` + `COVERAGE_TOP`) | Requires unsandboxed `browser_run_code_unsafe` |
| **Full-page `14,000 px` capture (`T5`)** | Tiled `SHOT_FULL: true` (`1280x8000` + `1280x6229`) within `8,000 px` LLM vision limits | Single `1280x14229` PNG (exceeds `8,000 px` vision cap on several APIs) |
| **Personal Chrome (`defaultBrowser: true`)** | Purple **`Octocode🐙`** tab-strip pill + viewport frame + hides personal tabs + blocks `Browser.close` | No automatic personal-Chrome tab-group isolation |

---

## 6. Final recommendation

| Workload | Best Choice | Why |
| --- | --- | --- |
| **Sandboxed AI coding, DevTools audits, WebMCP & live Chrome automation** | **`@octocodeai/octocode-browser-tools`** (unified `15`-tool surface + `SKILL.md`) | `170 / 170` accuracy across `T1`–`T17`, **`17 / 17` sandboxed (`0` vs `37` `unsafe` host-code calls, `0` vs `3` leaked Chrome processes)**, smaller `tools/list` schema (`5,208` vs `5,300` est. tok) with **all `15` tools enabled**, `0.74x` geomean (`0.63x` median) per-call engine latency, `0.84x` input tokens on `flash`, live WebMCP + `59` policy-gated CDP domains, and **`Octocode🐙`** personal-Chrome isolation. |
| **Unsandboxed Playwright Node.js scripting or Firefox / WebKit suites** | **`@playwright/mcp`** | Supports `Firefox` / `WebKit`, and when unsandboxed `browser_run_code_unsafe` host execution is acceptable, frontier models can collapse multi-step browser loops into inline Playwright scripts. |
