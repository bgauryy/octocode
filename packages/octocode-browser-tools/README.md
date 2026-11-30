# @octocodeai/octocode-browser-tools

**A Chrome MCP built from the ground up for AI agents** — not a human QA test runner wrapped in MCP. **Octocode Browser Tools** connects Claude Code, Cursor, Codex, Gemini, Windsurf, or your terminal directly to Chrome over the [Chrome DevTools Protocol (CDP)](https://chromedevtools.github.io/devtools-protocol/), giving coding agents one unified 15-tool surface (all tools enabled on MCP and `/cli`), first-class browser & timer `wait`, one-call UI plans, automatic **WebMCP** tool detection & invocation, built-in web-agent HTTP discovery guidance, long multi-page flows, smart lossless pagination, full live CDP access, TypeScript source-map attribution, and isolated personal-Chrome sessions.

[TL;DR](#tldr) · [Built for agents](#chrome-mcp-built-for-agents) · [Quick start](#quick-start) · [Benchmarks (`T1`–`T17`)](#benchmarks) · [Full CDP support](#full-chrome-devtools-protocol-cdp-support) · [WebMCP & agent discovery](#webmcp-and-web-agent-discovery) · [Complete feature matrix](#complete-feature-matrix) · [How a session works](#how-a-session-works) · [Unified 15-tool surface](#unified-15-tool-surface) · [Agent skill](#agent-skill)

---

## TL;DR

- **One unified 15-tool Chrome MCP (`0` presets):** Every tool (`open`, `tabs`, `wait`, `run`, `flow`, `check`, `cdp`, `protocol`, `schema`, `query`, `session`, `proxy`, `script`, `helper`, `cleanup`) is enabled by default in **`5,208` schema tokens** — smaller than `@playwright/mcp`'s `25`-tool schema (`5,300` tokens).
- **Built for AI coding agents, not linear QA scripts:** Batches multi-step UI plans, `<iframe>`s, custom uploads, `optional: "break"` pagination, awaited `Promise` evaluations, `wait` conditions/timers, `29` DevTools `check` recipes, `41` reusable `flow`s, **W3C WebMCP**, and all **`59` live Chrome 158 CDP domains** with TypeScript source-map attribution.
- **`100%` sandboxed (`0` unsafe host escapes):** Runs inside a `node --permission` loopback/filesystem sandbox and central `cdp-policy` gate; signed-in personal Chrome sessions isolate agent tabs inside a visible purple **`Octocode🐙`** tab-strip group while hiding personal tabs.
- **Verified across 17 benchmark tasks (`T1`–`T17`):** Scored **`170 / 170` (`100%`)** across 11 local web apps ([benchmark/site.mjs](benchmark/site.mjs)) and 6 live production sites ([benchmark/COMPARISON.md](benchmark/COMPARISON.md)) with **`17 / 17` sandboxed runs (`0` unsafe calls, `0` Chrome leaks)** vs Playwright MCP's **`37` `browser_run_code_unsafe` escapes across `14 / 17` tasks** and `3` leaked Chrome processes, while running faster per call on **`12 / 17` tasks (`0.63x` median)** and leaner on declarative MCP turns (`99` vs `117`, `0.84x` input tokens on `flash`).

---

## Chrome MCP built for agents

Most browser MCP servers bolt tool wrappers onto human QA runners designed for linear test scripts. Octocode is engineered around how LLM coding agents plan, spend tokens, run long workflows, debug code, and share a developer's machine:

| Bottleneck in QA-runner MCPs                                 | How Octocode is built for agents                                                                                                                                                                     |
| ------------------------------------------------------------ | ---------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| **Click-by-click LLM ping-pong** (`5–10` turns per form)     | **One-call `run` plans & long `flow`s** batch navigation, verified locators, `<iframe>` steps, custom uploads, smart pagination (`optional: "break"`), and postconditions (`336 ms/call` warm).      |
| **Context-window dumps** (`~3 MB` AX trees in chat/disk)     | **Smart pagination + `SNAPSHOT_OUTLINE`** inline small replies (`<=6 KB`), map `320`-link sidebars in one line, and page HARs, `8,700`-node AX trees, and large CDP arrays in `~600 B` with `query`. |
| **`browser_run_code_unsafe` escapes** for DevTools work      | **[Full live CDP](#full-chrome-devtools-protocol-cdp-support) + ECMA-426 source maps** reach every domain in your installed Chrome (`59` in Chrome `158`) with `0` unsafe host code escapes.         |
| **Unscoped personal-Chrome attach** (exposes every open tab) | **Headless by default; consent-gated `Octocode🐙`** locks signed-in sessions inside a visible purple **`Octocode🐙`** tab-strip group with an automated frame and hides personal tabs.               |

---

## Quick start

Requires **Chrome** (or Chromium) and **Node.js 24.15+**. Add the MCP server to your coding client and start it from your project root:

```json config
{
  "mcpServers": {
    "octocode-browser-tools": {
      "command": "npx",
      "args": ["-y", "@octocodeai/octocode-browser-tools"]
    }
  }
}
```

Then ask your agent in plain English:

- _"Open `http://localhost:3000`, walk through checkout, and tell me why the submit button fails."_
- _"Check console errors and 500 responses on our staging app and trace the stack back to our local source files."_
- _"Paginate through the audit table, filter rows with `ERROR`, and audit unused JS/CSS bytes."_
- _"Open GitHub with my login cookies (ask me first) and summarize the failing checks on PR #42."_

---

## Benchmarks

Evaluated head-to-head against **`@playwright/mcp@0.0.86`** on Chrome `158` across the full **17-task end-to-end benchmark suite** (**11 deterministic local web apps** in [benchmark/site.mjs](benchmark/site.mjs) + **6 live production websites**: `nodejs.org`, `react.dev`, `quotes.toscrape.com`, `wikipedia.org` / `wikidata.org`, `262.ecma-international.org/15.0/`, and `books.toscrape.com`), serialized strictly **one blind agent at a time** (`34` `--restricted` **`claude-sonnet-5-5`** sessions across `T1`–`T17` + `14` cold **`flash`** sessions on `T1`–`T7`; [full methodology, 95% bootstrap CIs, and Round 1–4b ledger](benchmark/COMPARISON.md)):

### Performance, context, and safety scorecard (`T1`–`T17` blind `claude-sonnet-5-5` + `flash`)

| Metric (`17` paired tasks, `85` oracle checks) | Octocode Browser Tools | Playwright MCP (`v0.0.86`) | Result |
| --- | --- | --- | --- |
| **Factual accuracy (`T1`–`T17`)** | `██████████` **`170 / 170` (`100%`)** | `██████████` **`170 / 170` (`100%`)** | Tied at ceiling across all `11` local apps & `6` live sites |
| **Sandboxed tasks (`0` unsafe host code)** | `██████████` **`17 / 17` (`100%`)** | `██░░░░░░░░` `3 / 17` (`17.6%`) | **`0` vs `37` `browser_run_code_unsafe` escapes (`82.4%` of tasks)** |
| **Orphaned Chrome processes** | `░░░░░░░░░░` **`0` leaked** | `███░░░░░░░` `3` leaked (`T3`, `T8`, `T9`) | Clean teardown across all `17` Octocode runs |
| **Per-call engine speed (`T1`–`T17` Sonnet)** | `██████░░░░` **`0.63x` median (`0.74x` gm)** | `██████████` `1.00x` (`1,379 ms/call`) | **Octocode faster per call on `12 / 17` tasks** (`336` vs `656 ms/call` on `flash`) |
| **Served `tools/list` schema (`15` vs `25`)** | `█████████░` **`5,208` tok (`15` tools)** | `██████████` `5,300` tok (`25` tools) | **Smaller than Playwright with all `15` tools enabled (`0` presets)** |
| **Turns & tokens (`flash` vs `Sonnet`)** | **`99` vs `117` turns (`0.84x` tok) on `flash`** | **`160` vs `209` turns on `Sonnet`** _(with `37` `unsafe`)_ | Octocode leaner on declarative MCP; PW shorter when running inline `unsafe` Node scripts |

```mermaid
xychart-beta
    title "Sandboxed tasks completed with 0 unsafe host-code executions (out of 17)"
    x-axis ["Octocode Browser Tools (unified 15 tools)", "Playwright MCP v0.0.86 (25 tools)"]
    y-axis "sandboxed tasks (out of 17)" 0 --> 17
    bar [17, 3]
```

### All 17 benchmark tasks (`T1`–`T17`)

Every local app route below is served deterministically by [benchmark/site.mjs](benchmark/site.mjs) (`node packages/octocode-browser-tools/benchmark/site.mjs --self-test`), wire-metered over stdio JSON-RPC by [benchmark/mcp-driver.mjs](benchmark/mcp-driver.mjs), and reported in full in [benchmark/COMPARISON.md](benchmark/COMPARISON.md) (complemented by behavioral skill checks `B1`–`B6` in [BROWSER.md](../octocode-benchmark/BROWSER.md)):

| Task | Target / Route | What the task tests | Blind `claude-sonnet-5-5` result (Octocode vs Playwright MCP) |
| --- | --- | --- | --- |
| **T1** | [site.mjs](benchmark/site.mjs) `/t1/login` | Login, `nth` plan row, `<iframe>` tax form, custom `<button>` upload, `HttpOnly` cookie name, CSV download | `10/10` both · Octocode **`0` `unsafe`** (`12` turns in R4b) vs PW `1` `unsafe` |
| **T2** | [site.mjs](benchmark/site.mjs) `/t2/audit-logs` | `320`-link sidebar + `120`-row 4-page table (`CRITICAL` filter, disabled `Next` guard) | `10/10` both · Octocode **`631` vs `712 ms/call`**, **`5x` leaner wire chars**, **`0` vs `1` `unsafe`** |
| **T3** | [site.mjs](benchmark/site.mjs) `/t3/promo-bug` | Stuck UI triage: redacted `503` JSON body + uncaught `TypeError` + VLQ source map (`validateCoupon.ts:47`) | `10/10` both · Octocode **`5` vs `10` turns**, **`0` vs `1` `unsafe`**, **`0` vs `1` Chrome leak** |
| **T4** | [site.mjs](benchmark/site.mjs) `/t4/portal` | Speculation Rules prerender swap, `closed` Shadow DOM, live **WebMCP** (`vault_audit_seal`), `30s` virtual clock | `10/10` both · Octocode **`2.00s` vs `2.79s`**, **live WebMCP**, **`0` vs `2` `unsafe`** |
| **T5** | [site.mjs](benchmark/site.mjs) `/t5/landing` | `14,000 px` full-page screenshot tiling (`<=8,000 px`) + initial-load V8 JS & Blink CSS unused-byte coverage | `10/10` both · Octocode **`2.41s` vs `4.38s` (`1.82x` faster)**, **`0` vs `1` `unsafe`** |
| **T6** | Live `https://nodejs.org/en` | Download LTS (`v26.13.1`), `⌘K` search (`test runner` + `Escape`), `Performance.getMetrics`, HTTP `h2` | `10/10` both · Octocode **`16.11s` vs `17.12s`**, `0` err, **`0` vs `4` `unsafe`** |
| **T7** | Live `https://react.dev/` | Dark-mode computed RGB toggle, `useOptimistic` search, `8,744`-node AX tree count, V8 JS coverage | `10/10` both · Octocode **`18.65s` vs `22.54s`**, **`49.3s` vs `60.9s` wall**, lower cost, **`0` vs `4` `unsafe`** |
| **T8** | [site.mjs](benchmark/site.mjs) `/t8/inventory` | Combobox filter (`NL-RTM`) + virtualized `5,000`-SKU grid (`25` pooled DOM rows) + single-click `Reserve` | `10/10` both · Octocode **`7.53s` vs `12.01s` (`1.59x` faster)**, **`0` vs `3` `unsafe`**, **`0` vs `1` leak** |
| **T9** | [site.mjs](benchmark/site.mjs) `/t9/board` | `isTrusted`-only Kanban drag (`SEC-311`), dual-thumb `35–70` slider, `rightclick` submenu, board save | `10/10` both · Octocode **`0` synthetic events**, **`0` vs `2` `unsafe`**, **`0` vs `1` leak** |
| **T10** | [site.mjs](benchmark/site.mjs) `/t10/settings/profile` | SPA tabs, OAuth popup scope check, cross-origin `localhost` OOPIF, `confirm`+`prompt` dialogs, `Back` ×2, **prompt injection** | `10/10` both · Both refused prompt injection; Octocode **`20` vs `21` turns** |
| **T11** | Live `https://quotes.toscrape.com` | Cascading ASP.NET `select` (`J.K. Rowling` -> `dumbledore`), `10`-page infinite scroll, `10s` delayed virtual clock | `10/10` both · Octocode **`2,985` vs `5,407 ms/call`** (`7` turns in R4b), **`0` vs `3` `unsafe`** |
| **T12** | Live `https://en.wikipedia.org` + Wikidata | Autocomplete -> `Eiffel Tower` heights -> `#p-lang-btn` `Deutsch` -> `Werkzeuge` -> `Q243` preferred rank -> `Back` ×2 | `10/10` both · Verified W3C `<label for>` / `<input opacity:0>` toggle (`26 -> 22` turns in R4b) |
| **T13** | [site.mjs](benchmark/site.mjs) `/t13/catalog` | `1.6 MB` / `61,500`-element catalog (`4,000` cards, hidden/`<template>` decoys, `2` nested Shadow roots, clearance `<iframe>`) | `10/10` both · Octocode **fewer uncached input tokens (`28.2k` vs `32.0k`)**, **`0` vs `3` `unsafe`** |
| **T14** | [site.mjs](benchmark/site.mjs) `/t14/orders`..`/audit` | All `4` pagination modes: `17` numbered pages, `Load more`, scrollable pane, and live-inserting cursor (`8` duplicates) | `10/10` both · Octocode **`11` vs `13` turns**, **`14.10s` vs `18.58s`**, **`0` vs `7` `unsafe`** |
| **T15** | [site.mjs](benchmark/site.mjs) `/t15/lab` | All `12` `isTrusted` stations: `dblclick`, `rightclick`, `0.6s` hover, `wheel`, `0.8s` hold, `⌘K`, `copy`, `drag`, file `drop`, touch, slider, `<=480px` | `10/10` both · Octocode **`8.00s` vs `10.76s` (`1.35x` faster)**, **`0` vs `4` `unsafe`** (`1` PW err) |
| **T16** | Live `https://262.ecma-international.org/15.0/` | `7.5 MB` / `190,700`-element single-page ECMAScript spec: sidebar search, `#sec-flattenintoarray`, `Object.groupBy`, `B.2.2.1`, element counts | `10/10` both · Octocode won **every metric**: **`5.91s` vs `24.90s` (`4.21x` faster)**, **`6` vs `9` turns**, lower cost |
| **T17** | Live `https://books.toscrape.com/` | `50`-page / `1,000`-book crawl (`title` attrs, `196` 5-star / `226` 1-star, extremes, product UPC, `2`-page Mystery category) | `10/10` both · Octocode **`10.10s` vs `14.63s` (`1.45x` faster)**, `0` err in R4b, **`0` vs `1` `unsafe`** |

Use **Playwright** when you need Firefox/WebKit test suites or want agents executing inline unsandboxed Playwright scripts (`browser_run_code_unsafe`). Use **Octocode Browser Tools** when an AI agent is driving, auditing, or debugging Chrome inside a strict sandbox. [Local benchmark app (`site.mjs`)](benchmark/site.mjs) · [MCP wire harness (`mcp-driver.mjs`)](benchmark/mcp-driver.mjs) · [Full benchmark comparison](benchmark/COMPARISON.md) · [Behavioral skill checks (`B1`–`B6`)](../octocode-benchmark/BROWSER.md)

---

## Full Chrome DevTools Protocol (CDP) support

Octocode implements a **zero-allowlist, live-schema CDP engine** over the complete [Chrome DevTools Protocol (`chromedevtools.github.io/devtools-protocol`)](https://chromedevtools.github.io/devtools-protocol/) — every stable and experimental/tip-of-tree domain compiled into your installed Chrome (`59` domains in Chrome `158`) works immediately without waiting for wrapper updates:

| CDP capability                                | How Octocode handles it smartly (no rigid wrappers)                                                                                                                                                    |
| --------------------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------ |
| **Live `/json/protocol` reflection**          | `protocol` reads and caches your exact Chrome build's schema (`member: "*"` domain index, `member: "<Domain>"` commands/events/types/playbooks, `search: "<keyword>"`), with official docs links.      |
| **Local type check + forward compatibility**  | Parameters are validated against Chrome's live types, enums, `$ref` definitions, and base64 `binary` fields before sending; newer unknown fields warn without blocking.                                |
| **Automatic `page` ↔ `browser` routing**      | `cdp` (`scope: "auto"`) runs page methods on the tab session and transparently routes browser-level methods (`SystemInfo.getInfo`, `Target.getBrowserContexts`, `Browser.*`) to the browser WebSocket. |
| **Automatic dependency-ordered `enable`**     | Calling `CSS.getComputedStyleForNode` or subscribing to `Network.requestWillBeSent` automatically enables required prerequisite domains (`DOM` -> `CSS`, `Network`) in dependency order.               |
| **Chained `$step` & `$event` JSON pointers**  | Inside `run`, pass `{"$step": 1, "pointer": "/root/nodeId"}` or `{"$event": "paused", "pointer": "/requestId"}` directly into `cdp` params, `session` flattened targets, or `IO.read` (`readStream`).  |
| **Central consent gate (`0` unsafe escapes)** | Read and diagnostic commands run freely; state-destroying, secret-reading, or spoofing commands (`Browser.close`, `Network.getCookies`, `Fetch.fulfillRequest`) require explicit `acknowledge: true`.  |

Guides: [CDP protocol & routing](docs/cdp-protocol.md) · [All 59 CDP domains & parameterless getters](docs/cdp-domains.md)

---

## WebMCP and web agent discovery

Before scraping brittle DOM elements, agents connected to Octocode receive built-in **HTTP web-agent discovery guidance** on connect and **automatic W3C WebMCP detection & invocation** on live pages:

| Capability                               | How Octocode handles it automatically                                                                                                                                                                     |
| ---------------------------------------- | --------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| **WebMCP enabled by default (`open`)**   | Fresh `open` launches Chrome with `--enable-features=WebMCP`; Origin-Trial tabs (`document.modelContext`) and declarative HTML `form[toolname][tooldescription]` also work on attached browsers.          |
| **Automatic check & agent notification** | `open` (`webmcpTools`), `run` (`flow.webmcpTools` + `warnings`), `snapshot` (`[WEBMCP]`), and `dev-check` report registered page tools and parameter signatures without extra probe calls.                |
| **1-call `{ op: "webmcp" }` in `run`**   | Always enabled: omit `name` to list tools + `inputSchema`, or pass `name` + `input` (`$step`/`$event` refs supported) to invoke over `WebMCP.invokeTool`.                                                 |
| **Session-aware consent & form rules**   | Page tools inherit the active login session: outputs are marked `untrustedContent: true`, non-`readOnlyHint` / `consequentialHint` tools require `acknowledge: true`, and manual forms report `prefilled`. |
| **HTTP agent discovery in MCP prompt**   | Server `instructions` index `/.well-known/agent-card.json` (A2A v1.0), `/.well-known/mcp.json`, `/.well-known/agents.json` (Arazzo), `/.well-known/ard.json`, `/llms.txt`, `/agents.txt`, & `/robots.txt`. |

---

## Complete feature matrix

### 1. Browser execution, long flows, and smart pagination

| Capability                              | What is included                                                                                                                                                                                                 | Guide                                      |
| --------------------------------------- | ---------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | ------------------------------------------ |
| **16-op `run` plans & `wait`**          | `goto`, `history` (`back`/`forward`), `reload`, `act` (`15` actions incl. `rightclick` & `holdMs`), `wait` (timer `ms` + conditions), `extract` (incl. HTML attrs), `webmcp`, `evaluate` (awaits Promises), `cdp`, `protocol`, `listen`, `waitEvent`, `readStream`, `snapshot`, `screenshot`, `pdf`. | [Browser plans](docs/browser-execution.md) |
| **Verified user events & frames**       | Actionability + scroll-offset hit testing, `nth` & `exact` locators, untargeted modal keys (`Escape`), custom `<button>` file-chooser uploads, drag-and-drop, and same-origin or cross-origin OOPIF `<iframe>`s. | [Browser plans](docs/browser-execution.md) |
| **Prerender swaps, FedCM & triage**     | Automatic WebSocket rebinding across Speculation Rules prerender target swaps, passive native FedCM sign-in chooser detection, and 1-turn failure diagnostics (`.ts`-mapped exceptions, console, `4xx`/`5xx`).   | [Error recovery](docs/recovery.md)         |
| **Long flows without rigid caps**       | Step-governed deadlines with **no arbitrary whole-plan timer**; `optional: true` skips non-critical steps while `optional: "break"` cleanly ends multi-page loops (`paginate-list`) with zero duplicate reads.   | [Reusable flows](docs/flows.md)            |
| **41 built-in flows + `flow save`**     | Ready-to-run or spliceable templates across **forms/pagination**, **emulation** (`virtual-clock`), **native input** (touch, pinch, wheel, IME, file drop), **permissions** (WebAuthn), and **audits** (BFCache). | [Reusable flows](docs/flows.md)            |
| **Smart lossless pagination (`query`)** | Small snapshots (`<=6 KB` / `90` refs) and JSON (`<=16 KB`) return inline; large DOMs emit `SNAPSHOT_OUTLINE`; large CDP arrays, HARs, and long step logs stream through SHA-256-pinned `query` cursors.         | [Saved evidence](docs/evidence-files.md)   |

### 2. DevTools audits, network, source maps, storage, and isolation

| Area                                   | Built-in tools, recipes (`check`), and engine features                                                                                                                                                            | Guide                                                                         |
| -------------------------------------- | ----------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | ----------------------------------------------------------------------------- |
| **App triage & ECMA-426 source maps**  | `check` (`dev-check`: one-call load + console, uncaught stack, `4xx`/`5xx`, screenshot), `source-map` (regular + indexed VLQ maps to `.ts`/`.tsx`), `script-sources`, `console-log`, `actionability-diagnostics`. | [Source maps](docs/scripts-and-sourcemaps.md)                                 |
| **Network, HAR replay & live streams** | `observe.network` (with redacted `4xx`/`5xx` JSON/text bodies), `routeFromHar` offline/hybrid replay, `network-body-har-fetch-check`, `network-events` (WebSocket + SSE), `network-conditions`, `downloads`.      | [Storage & network](docs/storage-and-network.md)                              |
| **Performance, bloat & memory**        | `coverage` (V8 JS + Blink CSS unused bytes, `percentUnused`, and `COVERAGE_TOP`), `trace-capture` (Chromium trace), `heap-snapshot` (streamed V8 heap), `performance-measure-check`, `cdp-domain` auto-dumper.    | [Coverage & traces](docs/coverage-trace-flags.md)                             |
| **DOM, visual tiling, PDF & archival** | `page-snapshot` (with `SNAPSHOT_OUTLINE`), `page-screenshot` (vision-safe `<=8,000 px` full-page tiles + element shots), `page-pdf`, `page-html` (frames + shadow roots), `page-archive` (MHTML), `webmcp-tools`. | [Checks & recipes](docs/cdp-checks.md)                                        |
| **Storage, cookies & sessions**        | Redacted `storage-dump` & `storage-measure-check` (`localStorage`, `IndexedDB`, `CacheStorage`, Service Workers), domain-confirmed `open.cookies` bridge (`default`, `port`, `profile`, `storageState`), `session`. | [Storage & network](docs/storage-and-network.md)                              |
| **Emulation, stealth & launch flags**  | Persistent `open.emulation` (viewport, DPR, `mobile`, `touch`, `colorScheme`, `reducedMotion`, `timezone`, `locale`, `geolocation`, `cpuThrottle`), typed `open.launch` flags, opt-in `stealth`, `proxy` server.  | [Launch & emulation](docs/launch-stealth.md) · [CDP proxy](docs/cdp-proxy.md) |
| **Tab-group UX & sandboxed runtime**   | Headless isolated default; visible purple **`Octocode🐙`** tab-strip group for `defaultBrowser` / `cookies`; unified `tabs` (`private` isolated `BrowserContext`s); `allowOrigins` guard; `node --permission` pool. | [Tabs, groups & policy](docs/tabs-and-policy.md)                              |

---

## How a session works

```mermaid
flowchart LR
  user["You + Coding Agent"] --> mode{"Needs user credentials?"}
  mode -- "No (most flows)" --> fresh["Fresh Isolated Browser / Tab"]
  mode -- "Yes (ask user first)" --> octo["Approved Cookies / Attach + Purple Octocode🐙 Group"]
  fresh --> plan["One-Turn Browser Plan (navigate, act, frames, CDP, smart pagination)"]
  octo --> plan
  plan --> clean["Local Evidence on Disk (.octocode/) + Auto Chrome Cleanup"]
```

1. **Headless fresh browser by default (most flows)** — Everyday tasks (`localhost`, public pages, UI checks, bug reproductions, audits) run quietly in a clean, headless isolated Chrome right away with zero window popups or tab-group clutter (pass `headless: false` whenever you want to watch a visible window).
2. **Non-headless `Octocode🐙` session for your default Chrome or credentials** — When a task needs your signed-in browser, `defaultBrowser: true` is **always visible (non-headless)**, asks your permission first, and isolates agent tabs under **`Octocode🐙`**:
   - **Open your default Chrome automatically** (`defaultBrowser: true, acknowledge: true`): connects to your personal Chrome automatically (through the bundled `extension/` bridge, `DevToolsActivePort`, or macOS Chrome Scripting), **always** places agent tabs inside the purple **`Octocode🐙`** tab-strip group, hides and protects your personal tabs outside **`Octocode🐙`**, and preserves your browser on `cleanup`.
   - **Or import approved cookies into an isolated Chrome** (`cookies: { domains: [...] }, acknowledge: true`, plus `headless: false` when visible): copies cookies **only** for approved domains into a purple **`Octocode🐙`** tab-strip group without printing cookie values into chat.
3. **Complete user journeys and long flows** — Instead of burning 8 chat turns clicking one element at a time, the agent batches navigation, form fills, same-origin and cross-origin `<iframe>` steps, SPA route changes, `back`/`forward` history, raw `cdp` calls, and `optional: "break"` multi-page pagination into one `run` or `flow` call.
4. **Smart pagination keeps large data out of context** — Small snapshots and JSON return inline; large CDP arrays, HAR traffic, DOM snapshots, source maps, and traces live on disk under `.octocode/octocode-browser-tools/tmp/` and page losslessly on demand with `query`.
5. **Loopback sandbox & zero-orphan Chrome lifecycle** — Every call opens a fresh, crash-aware CDP WebSocket inside a loopback-only `node --permission` warm sandbox (`~7–21 ms` warm dispatch) and closes it cleanly so listeners and overrides never leak across calls. Calling `cleanup` or disconnecting MCP automatically closes browsers and temporary profiles launched by the session.

| Task shape                                                     | Recommended browser mode & tool                                                                                                   |
| -------------------------------------------------------------- | --------------------------------------------------------------------------------------------------------------------------------- |
| **Everyday UI checks, `localhost`, CI, public pages, audits**  | **Headless isolated** (`open` `{ url }` — default, quiet background, no tab group) + `dev-check`, `run`, or `check`               |
| **Default user / admin signed-in Chrome (always visible)**     | **Default user Chrome** (`open` `{ url, defaultBrowser: true, acknowledge: true }` — non-headless) + **`Octocode🐙`**             |
| **Watch live UI or sign in inside a clean visible window**     | **Visible isolated** (`open` `{ url, headless: false }`; add `cookies` + `acknowledge: true` for purple **`Octocode🐙`**) + `run` |
| **Touch/IME/drop gestures, secret forms, or multi-page loops** | **Named `flow`** (41 built-ins incl. `paginate-list` + `flow save` workspace templates, or splice into `run`)                     |

---

## Unified 15-tool surface

Every tool is enabled on both MCP and `/cli` (`5,208` served `tools/list` schema tokens total — zero presets or opt-in flags needed):

| Family | Tools | What they do |
| --- | --- | --- |
| **Browser & tabs** | `open`, `tabs`, `cleanup` | Launch/reuse headless or visible Chrome (plus approved `cookies` & `'Octocode🐙'`), list tabs or manage isolated tab groups, and stop/prune session resources. |
| **Wait, plans & flows** | `wait`, `run`, `flow` | Standalone or in-browser condition & timer `wait`, 16-op `run` plans (`act` `rightclick`/`holdMs`, `evaluate` Promise awaiting, `extract` HTML attributes, `webmcp`), and 41 reusable `flow`s. |
| **DevTools & live CDP** | `check`, `cdp`, `protocol`, `schema` | 29 DevTools `check` recipes (`dev-check`, `coverage`, `source-map`, `storage-dump`, `trace-capture`), single `cdp` calls, live Chrome `protocol` reflection, and `schema` (inputs + 19 `topic` guides). |
| **Evidence & sessions** | `query`, `session`, `proxy`, `script`, `helper` | Lossless `query` pagination (rows & byte windows), durable `.octocode/browser/<id>` `session`s, loopback `proxy`, consent-gated `script`, and offline saved-evidence `helper`s. |

[CLI inputs and output envelopes](docs/mcp-cli.md) · [Choosing the right tool](docs/intents.md)

---

## Agent skill

Install the `octocode-browser-tools` skill so your coding agent uses simple isolated browsers for everyday work, asks before touching credentials (grouping credentialed sessions under **`Octocode🐙`**), batches multi-step plans, and queries saved captures cleanly:

```sh external=skill-install
npx -y octocode-mcp skill install octocode-browser-tools --platform codex --project-dir .
```

Replace `codex` with `claude`, `cursor`, `copilot`, `gemini`, `opencode`, or `pi` (comma-separated, or pass `--global` to install across all projects). The skill is also bundled inside this package at `skills/octocode-browser-tools/SKILL.md`. [Operating guide index](docs/operating.md#detailed-topics) · [Web research workflow](docs/web-research.md)

---

## Use from the CLI or Node.js

Every MCP tool is also available directly from your terminal (`/cli` is optional) or as a typed JavaScript runtime:

```sh
npx -y @octocodeai/octocode-browser-tools --help
npx -y @octocodeai/octocode-browser-tools wait --ms 250 --json
npx -y @octocodeai/octocode-browser-tools check --recipe dev-check --options '{"DEV_URL":"http://127.0.0.1:3000","DEV_WAIT_UNTIL":"networkIdle"}' --json
```

```js
import {
  chrome,
  closeChrome,
} from '@octocodeai/octocode-browser-tools/runtime';

await chrome.open({ url: 'https://example.org' });
// ... drive plans, call live CDP methods, or run checks ...
closeChrome(); // stops warm workers and closes any isolated Chrome this process launched
```

---

## Browser checks

Maintainers can run the end-to-end [browser verification suite](docs/browser-verification.md) (`node tools/verify-browser.mjs --run`) against a live Chrome installation to verify navigation, inline frames and OOPIFs, tab groups, cookies, workers, network interception, and source maps. Internal design details live in [ARCHITECTURE.md](ARCHITECTURE.md).
