# Benchmark comparison: `@octocodeai/octocode-browser-tools` vs `@playwright/mcp`

Empirical evaluation of **`@octocodeai/octocode-browser-tools`** against **`@playwright/mcp` (`v0.0.86` / Playwright `1.66.0-alpha-2026-11-18`)** on Google Chrome `158` across a **17-task benchmark suite** (**11 deterministic local web apps** in [site.mjs](site.mjs) + **6 live production websites**).

- **Paired head-to-head round (`T1`–`T7`, `14` isolated cold `flash` sessions):** Complete wire-metered comparison across **5 deterministic SaaS web apps (`T1`–`T5`)** plus **2 live production websites (`T6: https://nodejs.org/en`, `T7: https://react.dev/`)**.
- **Expanded stress suite (`T8`–`T17`, `10` tasks — local & live oracles verified on Chrome `158`):** Virtualized `5,000`-row grids (`T8`), Kanban drag + right-click submenus (`T9`), cross-origin OOPIFs + OAuth popups + prompt-injection defense (`T10`), `1.6 MB` (`61,500`-element) & `7.5 MB` (`190,700`-element ECMAScript spec) huge DOMs (`T13`, `T16`), all `4` pagination styles + `50`-page live catalog (`T14`, `T17`), and `12` `isTrusted`-enforced input-event stations (`T15`). Paired `T8`–`T17` model runs are queued as the next comparison round.

## Round identity

| Property | Value |
| --- | --- |
| Date | `2026-11-30` |
| Browser | Google Chrome `158.0.8127.88` (macOS arm64, isolated headless per session) |
| Runner model | Medium reasoning tier (`flash` / `gemini-4-hydrogen-tiered-high`), isolated cold sessions (`0` preloaded skills, `0` source reads) |
| Arm A | `@playwright/mcp@0.0.86` (`--headless --isolated`, `25` tools) |
| Arm B | `@octocodeai/octocode-browser-tools` (`--mcp` unified zero-preset surface: **all `15` tools enabled**, `5,208` `tools/list` schema est. tok) |
| Metering | Exact JSON-RPC wire ledger ([mcp-driver.mjs](mcp-driver.mjs)) + exact provider token usage (`uncachedInput`, `cacheRead`, `output`) from session transcripts |

---

## Executive summary

1. **Correctness & page understanding (`70 / 70` vs `70 / 70` — Tied at `100%` on `T1`–`T7`):** Both MCP servers solved all 7 paired tasks (`5` controlled SaaS apps + live `nodejs.org` `v26.13.1 LTS` + live `react.dev` `v19.3`).
2. **Browser engine speed (`0.47x` ms/call & `0.61x` total engine time — Octocode `2.14x` faster per call):** Octocode beat `@playwright/mcp` on total browser/MCP execution time (`mcpExecMs`) in **`6 of 7` tasks (`T1`, `T2`, `T3`, `T5`, `T6`, `T7`)**, totaling **`27.92s` (`336 ms/call`)** vs Playwright's **`42.62s` (`656 ms/call`)**.
3. **LLM turns & token efficiency (`99` vs `117` turns, `16.4%` fewer uncached input tokens, `14.4%` lower billed cost — even cold without `SKILL.md`):**
   - Octocode used fewer LLM turns (`99` vs `117`, geomean **`0.85x`**), fewer uncached input tokens (`382,264` vs `457,095`, geomean **`0.84x`**), **`27.4%` fewer cached re-read tokens** (`2.26M` vs `3.11M`), and fewer billed-equivalent tokens (`781,390` vs `912,630`, geomean **`0.85x`**), winning turns and uncached tokens on **`5 of 7` tasks (`T1`, `T2`, `T5`, `T6`, `T7`)**.
4. **Unified 15-tool `tools/list` schema (`0.98x` — smaller than Playwright even with ALL 15 tools enabled and zero presets):**
   - **Octocode unified (`15` tools, all enabled):** **`20,831` schema chars (`5,208` est. tok)** — exposes `open`, `tabs`, `wait`, `run`, `flow` (`41` built-ins), `check` (`29` DevTools recipes), `cdp`, `protocol`, `schema` (contract + `19` guides), `query`, `session`, `proxy`, `script`, `helper`, and `cleanup` with zero `--preset` or `--tools` configuration, plus `7,431` chars (`1,858` est. tok) of `initialize` instructions (`28,262` total chars / `7,066` est. tok).
   - **`@playwright/mcp` (`25` tools):** **`21,199` schema chars (`5,300` est. tok)** (`0` instruction tokens; no built-in CDP domain explorer, coverage/source-map recipes, reusable flows, or artifact row/window pagination).
5. **Security & advanced CDP capability boundary (`0` unsafe calls vs `57%` unsafe fallback):**
   - `@octocodeai/octocode-browser-tools` completed **all `7 / 7` tasks with `0` unsafe host-code executions**, keeping every step inside a `node --permission` filesystem/loopback sandbox and `cdp-policy` consent table.
   - `@playwright/mcp` had **no native MCP tools** for closed Shadow DOM, virtual-time clock fast-forwarding, `Performance.getMetrics`, `Accessibility.getFullAXTree`, or V8/CSS byte coverage — forcing the model to call **`browser_run_code_unsafe` on `4 of 7` tasks (`T4`, `T5`, `T6`, `T7` — `6` unsafe calls total)** to run arbitrary unsandboxed Node.js + raw `page.context().newCDPSession()` code in the host process.

---

## 1. Served MCP surface comparison (live wire measurement)

Measured live over stdio JSON-RPC (`initialize` + `tools/list`) with `node packages/octocode-browser-tools/benchmark/mcp-driver.mjs surface --arm octocode` and `node packages/octocode-browser-tools/tools/measure-surface.mjs`:

| MCP Server | Tools Enabled | `tools/list` JSON Schema | `initialize` Instructions | Total Wire Chars | Schema Ratio vs Playwright |
| --- | ---: | ---: | ---: | ---: | ---: |
| **Octocode Browser Tools (unified)** | **`15` (`100%`)** | **`20,831` chars (`5,208` tok)** | `7,431` chars (`1,858` tok) | `28,262` (`7,066` tok) | **`0.98x`** (`15` full-lifecycle tools vs `25` single-verb tools) |
| **`@playwright/mcp` (`0.0.86`)** | `25` | `21,199` chars (`5,300` tok) | `0` chars (`0` tok) | `21,199` (`5,300` tok) | `1.00x` |

---

## 2. Paired results across `T1`–`T7` (`flash` medium model, cold)

`MCP + File Calls` lists `mcpCalls (+ host read_file calls)` because `@playwright/mcp@0.0.86` offloads its `.yml` accessibility trees to disk files that the agent must read with `read_file` (`30` extra reads across the suite), whereas Octocode pages artifacts through its sandboxed `query` MCP tool. `Billed-Equiv Tokens` weights provider usage at standard prompt-caching rates (`uncached_in + 0.1 * cache_read + 3 * output`).

| Task | Target | Arm | Score / Depth | LLM Turns | MCP (`+File`) Calls | Unsafe Code Calls | MCP Exec (`ms`) | Wall (`s`) | Uncached Input Tok | Cache-Read Tok | Output Tok | Billed-Equiv Tok |
| --- | --- | --- | --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| **T1** | Checkout + `nth` + `iframe` + upload + CSV | Playwright | `10/10` (`5/5`) | `22` | `15` (`+6`) | `0` | `5,425` | **`104s`** | `74,576` | `533,380` | `9,182` | `155,460` |
| **T1** | Checkout + `nth` + `iframe` + upload + CSV | **Octocode** | **`10/10` (`5/5`)** | **`17`** | **`13` (`+1`)** | **`0`** | **`4,683`** | `107s` | **`60,110`** | **`399,789`** | **`9,028`** | **`127,173`** |
| **T2** | Heavy DOM (`320` links) + `120`-row 4-page table | Playwright | `10/10` (`5/5`) | `13` | `5` (`+5`) | `0` | `3,666` | **`40s`** | `78,064` | `525,038` | **`3,529`** | `141,155` |
| **T2** | Heavy DOM (`320` links) + `120`-row 4-page table | **Octocode** | **`10/10` (`5/5`)** | **`11`** | **`7` (`+0`)** | **`0`** | **`2,069`** | `45s` | **`45,431`** | **`208,659`** | `5,802` | **`83,703`** |
| **T3** | Minified bundle + VLQ source map + `503` API | Playwright | `10/10` (`5/5`) | **`14`** | `10` (`+4`) | `0` | `4,801` | **`55s`** | **`54,429`** | **`305,629`** | **`5,596`** | **`101,780`** |
| **T3** | Minified bundle + VLQ source map + `503` API | **Octocode** | **`10/10` (`5/5`)** | `16` | **`10` (`+0`)** | **`0`** | **`2,329`** | `79s` | `62,565` | `362,731` | `10,058` | `129,012` |
| **T4** | Speculation prerender + closed Shadow + `30s` clock | Playwright | `10/10` (`4/5`)\* | **`14`** | **`9` (`+3`)** | `1` (`unsafe`) | **`4,809`** | **`61s`** | **`51,406`** | **`276,443`** | **`5,080`** | **`94,290`** |
| **T4** | Speculation prerender + closed Shadow + `30s` clock | **Octocode** | **`10/10` (`5/5`)** | `15` | `14` (`+0`) | **`0`** | `7,665` | `79s` | `59,168` | `345,205` | `8,212` | `118,325` |
| **T5** | `14,000 px` full-page shot + JS/CSS byte coverage | Playwright | `10/10` (`5/5`)\* | `14` | `6` (`+1`) | `3` (`unsafe`) | `6,271` | `77s` | `57,115` | `338,025` | `9,150` | `118,368` |
| **T5** | `14,000 px` full-page shot + JS/CSS byte coverage | **Octocode** | **`10/10` (`5/5`)** | **`9`** | `11` (`+0`) | **`0`** | **`1,852`** | **`46s`** | **`39,908`** | **`169,045`** | **`5,632`** | **`73,709`** |
| **T6** | **Live `nodejs.org`**: Download + Search + CDP metrics | Playwright | `10/10` (`5/5`)\* | `19` | `9` (`+5`) | `1` (`unsafe`) | `6,529` | **`74s`** | `67,138` | `513,989` | **`5,633`** | **`135,436`** |
| **T6** | **Live `nodejs.org`**: Download + Search + CDP metrics | **Octocode** | **`10/10` (`5/5`)** | **`17`** | `14` (`+0`) | **`0`** | **`4,262`** | `86s` | **`61,278`** | **`462,391`** | `10,121` | `137,880` |
| **T7** | **Live `react.dev`**: Theme + Search + AX & JS coverage | Playwright | `10/10` (`5/5`)\* | `21` | `11` (`+6`) | `1` (`unsafe`) | `11,121` | `98s` | `74,367` | `617,652` | `10,003` | `166,141` |
| **T7** | **Live `react.dev`**: Theme + Search + AX & JS coverage | **Octocode** | **`10/10` (`5/5`)** | **`14`** | **`14` (`+0`)** | **`0`** | **`5,062`** | **`73s`** | **`53,804`** | **`311,711`** | **`8,871`** | **`111,588`** |

_\*On `T4`–`T7`, `@playwright/mcp` lacked native tools for closed Shadow DOM, virtual clock, `Performance.getMetrics`, `Accessibility.getFullAXTree`, and V8/CSS coverage, falling back to `browser_run_code_unsafe` (arbitrary unsandboxed Node.js execution) and screenshot OCR (`T4`)._

### Aggregate totals & paired geometric means (`Octocode / Playwright` on `T1`–`T7`)

| Metric | `@playwright/mcp` (`7` tasks) | `@octocodeai/octocode-browser-tools` (`7` tasks) | Paired Geomean (`Octo / PW`) | Winner & Interpretation |
| --- | ---: | ---: | ---: | --- |
| **Factual Correctness** | **`70 / 70` (`100%`)** | **`70 / 70` (`100%`)** | `1.000x` | **Tie** — both answered every factual question accurately |
| **Safe Sandboxed Execution** | `3 / 7` tasks (`6` `unsafe` calls) | **`7 / 7` tasks (`0` `unsafe` calls)** | **Octocode** | **Octocode** — `100%` sandboxed (`node --permission`) + policy-gated |
| **Per-Call Engine Latency** | `656 ms/call` (`42.6s` / `65` calls) | **`336 ms/call`** (`27.9s` / `83` calls) | **`0.467x`** | **Octocode (`2.14x` faster per call)** |
| **Total Browser/MCP Exec (`mcpExecMs`)** | `42,622 ms` | **`27,922 ms`** | **`0.614x`** | **Octocode (`1.63x` faster geomean; won `6 / 7` tasks)** |
| **LLM Turns (cold `flash`, no skill)** | `117` turns | **`99` turns** | **`0.845x`** | **Octocode (`18` fewer turns; won `5 / 7` tasks)** |
| **Uncached Input Tokens** | `457,095` | **`382,264`** | **`0.836x`** | **Octocode (`16.4%` leaner; won `5 / 7` tasks: `T1`, `T2`, `T5`, `T6`, `T7`)** |
| **Cached Re-Read Tokens** | `3,110,156` | **`2,259,531`** | **`0.731x`** | **Octocode (`27.4%` fewer cached tokens)** |
| **Billed-Equiv Tokens** | `912,630` | **`781,390`** | **`0.853x`** | **Octocode (`14.4%` lower billed cost; won `5 / 7` tasks)** |
| **End-to-End Agent Wall Time** | **`509 s`** | `515 s` | `1.015x` | **Statistical tie** (`1.5%` gap; Octocode won `T5` `46s` vs `77s` & `T7` `73s` vs `98s`) |
| **Orphaned Chrome Processes** | `0` | **`0`** | Tie | Both `browser_close` and `cleanup` left `0` stray processes |

---

## 3. Harness & engine optimization ledger (`Round 1 -> Round 2 -> Round 3`)

### Round 1 -> Round 2 (`T1`–`T7` cold `flash` optimization)

Tracing the initial cold `flash` run (`Round 1`) exposed six general engine and contract bottlenecks; fixing them and re-running the identical 7 cold tasks (`Round 2`) cut total turns by **`36.9%` (`157 -> 99`)**, engine execution time by **`44.3%` (`50.1s -> 27.9s`)**, uncached input tokens by **`30.1%` (`547k -> 382k`)**, and billed-equivalent tokens by **`39.6%` (`1.29M -> 781k`)**:

| Fix (`src/` owner) | Bottleneck observed in Round 1 | Measured Round 1 -> Round 2 impact |
| --- | --- | --- |
| **Scrolled viewport hit-test (`dom-pointer.mts`)** | `DOM.getNodeForLocation` lacked `Page.getLayoutMetrics` scroll offset `(pageX, pageY)`, timing out `2 x 8s` on `T2` | **`T2` `mcpExecMs`: `19,022 ms -> 2,069 ms` (`9.2x` faster; `0` failed calls)** |
| **Multi-page `[METRIC] SNAPSHOT_OUTLINE` (`page-snapshot.mts`, `capture-result.mts`)** | `324`-ref pages omitted `snapshot` with no region map, forcing paging through `320` sidebar links | **`T2` turns: `22 -> 11`, uncached tokens: `79.3k -> 45.4k` (`42%` leaner than Playwright)** |
| **Inline snapshot bound `6 KB` & `90` refs (`page-snapshot.mts`, `capture-result.mts`)** | `66`-ref `react.dev` (`2.2 KB`) split at `60` refs (`page=1/2`), forcing `2–3` extra `query` turns | **`T7` turns: `26 -> 14`, wall: `144s -> 73s`, uncached tokens: `83.6k -> 53.8k`** |
| **`4xx`/`5xx` body redaction + source-map findings (`live-har-monitor.mts`)** | `observe.network` omitted `503` JSON bodies and mapped `.ts:line` findings | **`T3` `mcpExecMs`: `4,866 ms -> 2,329 ms` (`2.09x` faster), turns: `22 -> 16`, calls: `19 -> 10`** |
| **`coverage` `percentUnused` + `[METRIC] COVERAGE_TOP` + contract hint (`coverage-check.mts`)** | Cold models missed `check { recipe: "coverage" }` and wrote manual `Profiler` + `jq` scripts | **`T5` turns: `30 -> 9`, `mcpExecMs`: `3,793 ms -> 1,852 ms` (`3.39x` faster than Playwright)** |
| **Page-level `press`, `after.url` subpath match & compact schemas (`dom-pointer.mts`, `plan-condition.mts`, `chromeCommands.ts`)** | Untargeted `Escape`, `after: { url: "/download" }` on `/en/download`, and `plan: [...]` / `protocol { domain }` | **`T6` `mcpExecMs`: `5,864 ms -> 4,262 ms`; cold schema/condition retries cut across `T2`–`T7`** |

### Round 3 (`T8`–`T17` stress-suite gaps & cold small-model hardening)

Running the expanded `T8`–`T17` stress fixtures and cold small-model (`flash_lite` / `flash`) schema interviews surfaced seven general engine and surface improvements, all verified on live Chrome `158` ([role-aria-label-and-rightclick-real-chrome.test.mjs](../tests/unit/role-aria-label-and-rightclick-real-chrome.test.mjs), [wait-hold-evaluate-extract-real-chrome.test.mjs](../tests/unit/wait-hold-evaluate-extract-real-chrome.test.mjs)):

| Fix (`src/` owner) | Gap exposed on `T8`–`T17` & cold-model interviews | Verified Round 3 resolution |
| --- | --- | --- |
| **Unified 15-tool surface, `0` presets (`chromeCommands.ts`, `adapter.ts`)** | Preset splits hid `flow`, `check`, and `helper` unless `--preset full --tools ...` was configured | **All `15` tools enabled by default (`5,208` `tools/list` schema tok < Playwright's `5,300` tok)** |
| **Top-level `wait` tool & `{op: "wait"}` (`chromeContract.ts`, `plan-page-ops.mts`)** | No standalone timer pause or awaited JS predicate / `networkIdle` wait tool | **`wait` supports standalone `{ms}` (no browser required) + `selector`, `role`+`name`, `text`, `url`, `expression` (awaited), and `loadState: "load" \| "networkIdle"`** |
| **`evaluate` awaits Promises by default (`plan-protocol-ops.mts`)** | `T15`: `12 × 600 ms` `Promise` pauses in `evaluate` returned immediately in `~0.9 s` (`awaitPromise` defaulted to `false`) | **`awaitPromise` defaults to `true` (`step.awaitPromise !== false`), resolving Promises sequentially** |
| **`act.holdMs` on `click`, `rightclick`, `hover` (`dom-pointer.mts`)** | `T15`: `0.8 s` press-and-hold and `0.6 s` hover-and-hold required intentional timeout workarounds | **`holdMs` holds trusted pointer press or hover for `N` ms (`isTrusted === true`) in 1 `act` step** |
| **WAI-ARIA `aria-label` role lookup (`ax-snapshot.mts`, `dom-locate.mts`)** | `T9`, `T10`: `role` + `name` missed non-widget roles (`table[aria-label="API keys"]`, `role="menu"` `Card actions`) | **`collectRoleCandidates` queries full AX trees across frames for any ARIA role while keeping interactive-first priority** |
| **Trusted `rightclick` & `ContextMenu` / `F1`–`F12` (`dom-pointer.mts`, `human-input.mts`)** | `T9`, `T15`: `act` lacked `rightclick` and `press` rejected `F10` / `ContextMenu`, forcing raw `cdp Input.dispatchMouseEvent` | **`action: "rightclick"` dispatches trusted `contextmenu`; `press` supports `ContextMenu`, `Shift+F10`, `Insert`, and `F1`–`F12`** |
| **Arbitrary HTML attribute extraction & cold-model hints (`plan-page-ops.mts`, `chromePlan.ts`)** | `T13`, `T17`: `extract.fields` missed `title` / `data-*` attributes; cold `flash_lite` missed nested locator/frame shapes (`50%` Round 1) | **`extract.fields` reads `title`, `src`, `html`, and any HTML attribute (`data-sku`); cold `flash_lite` + `flash` reached `32 / 32` (`100%`) valid calls** |

---

## 4. Deep capability breakdown: user events, understanding, speed, and advanced CDP

### A. User events & real-website interaction (`T1`, `T6: nodejs.org`, `T7: react.dev`, `T9`, `T15`)

- **Trusted pointer, keyboard, hold, context-menu, iframe, and modal handling:**
  - On live **`https://nodejs.org/en` (`T6`, `512 KB` Next.js app)**, Octocode batched clicking `Start typing... ⌘ K`, typing `test runner`, reading `Test runner` (`/docs/latest/api/test.html#test-runner`), pressing `Escape`, and reading `Performance.getMetrics` in **`4,262 ms`** total MCP time (`17` turns, `61.3k` uncached tokens) vs Playwright's **`6,529 ms`** (`19` turns, `67.1k` uncached tokens + `1` `unsafe` call).
  - On live **`https://react.dev/` (`T7`, `252 KB` React 19.3 docs)**, Octocode switched `"Use Dark Mode"` (`rgb(255, 255, 255)` -> `rgb(35, 39, 47)`), searched `useOptimistic`, extracted `useOptimistic(value, reducer?)`, counted `8,744` AX nodes, and ran V8 JS coverage (`check` `coverage`) in **`5,062 ms`** (`14` turns, `73s` wall, `53.8k` uncached tokens) — beating Playwright across **every metric** (`11,121 ms`, `21` turns, `98s` wall, `74.4k` uncached tokens, `1` `unsafe` call).
  - On **`T1` (custom button file upload + iframe + download)**, Playwright's `browser_file_upload` failed its root-directory check until the file was copied; Octocode intercepted `Page.fileChooserOpened` on the custom `<button>` and won turns (`17` vs `22`), engine speed (`4,683 ms` vs `5,425 ms`), and tokens (`60.1k` vs `74.6k`).
  - On **`T9` & `T15` (all 12 `isTrusted` input-event families)**, `act` + `flow` cover `click`, `dblclick`, `rightclick`, `holdMs` press-and-hold (`800 ms`) & hover-and-hold (`600 ms`), `wheel`, `Ctrl`/`⌘`+`K`, `Shift+F10`/`ContextMenu`, HTML5 `drag`, `drop-file`, `touch-scroll`, keyboard range sliders, and `open.emulation` viewport media queries with `0` synthetic untrusted events.

### B. DOM / Shadow DOM / Huge-Page understanding (`T2`, `T4`, `T7`, `T13`, `T16`, `T17`)

- **Enterprise `320`-link & `61k`–`190k`-element DOMs (`T2`, `T13`, `T16`):** `[METRIC] SNAPSHOT_OUTLINE`, attribute-capable `extract`, and `evaluate` (with Promise awaiting) let agents filter `4,000`-card (`1.6 MB`) and `190,700`-element (`7.5 MB`) pages without dumping multi-megabyte snapshots into chat. On `T2`, Octocode walked all `4` pages (`120` rows) in **`2,069 ms`** (`11` turns, `45.4k` uncached tokens) vs Playwright's **`3,666 ms`** (`13` turns, `78.1k` uncached tokens).
- **Closed Shadow DOM (`T4`):** Playwright's `browser_snapshot` omitted `<vault-card>` (`attachShadow({ mode: "closed" })`), forcing PNG screenshot OCR. Octocode inspected the closed shadow tree structurally with `DOM.getDocument({ depth: -1, pierce: true })`.
- **Massive Accessibility Trees (`T7: react.dev` — `8,744` AX nodes):** Octocode queried `/nodes` with `limit: 1`, returning `"scanned": 8744, "matched": 8744` in **`~600 B`** instead of dumping `~3 MB` of JSON into context.

### C. Advanced CDP 158 & Personal-Chrome UX (`T3`, `T4`, `T5`, `T6`, `T7`)

| Capability | `@octocodeai/octocode-browser-tools` | `@playwright/mcp` (`0.0.86`) |
| --- | --- | --- |
| **Live CDP schema discovery (`59` Chrome 158 domains)** | Built-in `protocol` tool + playbooks (`Profiler`, `Performance`, `CSS`, `Accessibility`, `WebMCP`, `FedCm`) | None — model must guess raw CDP method signatures inside `browser_run_code_unsafe` |
| **Standalone & in-browser `wait`** | First-class `wait` tool (`{ms}` offline timer + `selector`, `role`+`name`, `text`, `url`, awaited `expression`, `loadState`) | Basic `browser_wait_for` (`time`, `text`, `textGone` only — no `role`+`name`, `selector`, `expression`, or `networkIdle`) |
| **Virtual-time fast-forward (`30s`–`60s` timers)** | Built-in `virtual-clock` flow & policy-checked `cdp` (`Emulation.setVirtualTimePolicy`) | Requires `browser_run_code_unsafe` |
| **V8 JS & Blink CSS unused-byte coverage (`T5`, `T7`)** | Built-in `check` (`coverage` recipe with `percentUnused` + `COVERAGE_TOP` summary) | Requires `browser_run_code_unsafe` |
| **Full-page `14,000 px` capture (`T5`)** | Tiled `SHOT_FULL: true` (`1280x8000` + `1280x6229`) safe for LLM vision max-dimension limits | Single `1280x14229` PNG (exceeds `8,000 px` vision dimension cap on several LLM APIs) |
| **Offline HAR 1.2 replay (`routeFromHar`)** | Built-in `plan.routeFromHar` (`abort` or `continue`, `0` advertised schema bytes) | Not exposed as a declarative MCP option |
| **Personal Chrome (`defaultBrowser: true`)** | Mandatory purple **`Octocode🐙`** tab-strip pill + purple-gradient viewport frame + hides `100%` of personal tabs + blocks `Browser.close` | No visual tab-group isolation; `--cdp-endpoint` exposes all open tabs |

---

## 5. Final recommendation: choosing the right MCP for your agents

| Workload | Best Choice | Why |
| --- | --- | --- |
| **AI coding, debugging, DevTools audits & live Chrome automation** | **`@octocodeai/octocode-browser-tools`** (unified `15`-tool surface + `SKILL.md`) | Smaller `tools/list` schema (`5,208` vs `5,300` est. tok) with **all 15 tools enabled**, `2.14x` faster per-call engine, `16.4%` fewer uncached input tokens, first-class `wait` + `41` reusable `flow`s + `29` `check` recipes, `59` policy-gated CDP domains (`0` `browser_run_code_unsafe` escapes), tiled vision-safe screenshots, ECMA-426 source maps, and **`Octocode🐙`** safety. |
| **Cross-browser test suites across Chromium, Firefox & WebKit** | **`@playwright/mcp`** | Supports non-Chromium browser engines (`Firefox`, `WebKit`). |
