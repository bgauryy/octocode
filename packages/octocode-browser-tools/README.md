# @octocodeai/octocode-browser-tools

**A Chrome MCP built from the ground up for AI agents** — not a human QA test runner wrapped in MCP. **Octocode Browser Tools** connects Claude Code, Cursor, Codex, Gemini, Windsurf, or your terminal directly to Chrome over the [Chrome DevTools Protocol (CDP)](https://chromedevtools.github.io/devtools-protocol/), giving coding agents a lean 8-tool default surface, one-call UI plans, automatic **WebMCP** tool detection & invocation, built-in web-agent HTTP discovery guidance, long multi-page flows, smart lossless pagination, full live CDP access, TypeScript source-map attribution, and isolated personal-Chrome sessions.

[Built for agents](#chrome-mcp-built-for-agents) · [Quick start](#quick-start) · [Benchmarks](#benchmarks) · [Full CDP support](#full-chrome-devtools-protocol-cdp-support) · [WebMCP & agent discovery](#webmcp-and-web-agent-discovery) · [Complete feature matrix](#complete-feature-matrix) · [How a session works](#how-a-session-works) · [Tools and presets](#tools-and-presets) · [Agent skill](#agent-skill)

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

Evaluated head-to-head against `@playwright/mcp@0.0.86` across **[7 end-to-end web tasks](benchmark/TASKS.md)** — **5 deterministic SaaS web apps** ([benchmark/site.mjs](benchmark/site.mjs)) plus **2 live production websites** (**`nodejs.org`** and **`react.dev`**) — on Chrome `158` across `14` isolated medium-model (`flash`) sessions ([full methodology, wire ledgers, and reproduction scripts](benchmark/COMPARISON.md)).

### Performance, context, and safety scorecard

| Metric (`7` tasks, `35` ground-truth checks)  | Octocode Browser Tools (`v0.4.2`)               | Playwright MCP (`v0.0.86`)            | Result                                                               |
| --------------------------------------------- | ----------------------------------------- | ------------------------------------- | -------------------------------------------------------------------- |
| **Factual accuracy**                          | `██████████` **`70 / 70` (`100%`)**       | `██████████` **`70 / 70` (`100%`)**   | Tied (`100%` across SaaS, `nodejs.org`, and `react.dev`)             |
| **Per-call engine speed** _(lower is faster)_ | `█████░░░░░` **`336 ms/call`**            | `██████████` `656 ms/call`            | **`2.14x` faster** (`0.47x` geomean; **`27.9s` vs `42.6s`**)         |
| **Cold `flash` input & turns** _(no skill)_   | `████████░░` **`382k` tok (`99` turns)**  | `██████████` `457k` tok (`117` turns) | **`16.4%` leaner & `18` fewer turns** (`781k` vs `913k` billed)      |
| **Connect schema (`slim`/`research`/`full`)** | `█████░░░░░` **`2,913`–`4,878` tok**      | `██████████` `5,300` tok              | **`45%` / `18%` / `8%` smaller** (leaner even on `full`, incl. docs) |
| **Sandboxed tasks (`0` unsafe host code)**    | `██████████` **`7 / 7` (`100%`)**         | `████░░░░░░` `3 / 7` (`43%`)          | **`0` vs `6` `browser_run_code_unsafe` escapes**                     |
| **`react.dev` `8,742`-node AX audit**         | `█░░░░░░░░░` **`~600 B` (`query`)**       | `██████████` `~3 MB` (`+30` reads)    | Disk-backed pagination keeps model context clean                     |

```mermaid
xychart-beta
    title "Served MCP schema tokens on connect (lower is leaner)"
    x-axis ["Octocode slim (4)", "Octocode research (8)", "Octocode full (9)", "Playwright MCP (25)"]
    y-axis "estimated tokens (chars / 4)" 0 --> 6000
    bar [2913, 4368, 4878, 5300]
```

### Benchmark tasks at a glance

| Scenario                                                                                                                                     | Octocode                    | Playwright MCP            | What made the difference                                                                                                      |
| -------------------------------------------------------------------------------------------------------------------------------------------- | --------------------------- | ------------------------- | ----------------------------------------------------------------------------------------------------------------------------- |
| **[Multi-step SaaS checkout](benchmark/TASKS.md#t1-checkout-nested-iframe-custom-file-chooser-upload-and-invoice-download)**                 | **`4.68s`** · **Sandboxed** | `5.43s` · Sandboxed       | Fewer turns (`17` vs `22`) and input tokens (`60.1k` vs `74.6k`); handled custom `<button>` upload without folder errors.     |
| **[120-row enterprise table](benchmark/TASKS.md#t2-heavy-dom-4-page-audit-log-pagination-and-filtering)**                                    | **`2.07s`** · **Sandboxed** | `3.67s` · Sandboxed       | **`1.77x` faster** & **`42%` fewer input tokens** (`45.4k` vs `78.1k`); `SNAPSHOT_OUTLINE` skipped `320` sidebar links.       |
| **[Minified crash to TypeScript](benchmark/TASKS.md#t3-silent-promo-code-failure-minified-bundle-ecma-426-source-map-and-503-api-triage)**   | **`2.33s`** · **Sandboxed** | `4.80s` · Sandboxed       | **`2.06x` faster**; `observe.network` surfaced redacted `503` JSON + source-mapped `src/checkout/validateCoupon.ts:47`.       |
| **[Closed Shadow DOM & `30s` timer](benchmark/TASKS.md#t4-speculation-rules-prerender-swap-closed-shadow-dom-and-30-second-rotation-timer)** | `7.67s` · **Sandboxed**     | **`4.81s`** · `unsafe` JS | Pierced `mode: "closed"` Shadow DOM and fast-forwarded the `30s` clock over CDP; Playwright needed PNG OCR + `unsafe` code.   |
| **[`14,000 px` page & JS/CSS bloat](benchmark/TASKS.md#t5-14000-px-full-page-capture-and-unused-jscss-byte-coverage-audit)**                 | **`1.85s`** · **Sandboxed** | `6.27s` · `3x unsafe`     | **`3.39x` faster** (`9` vs `14` turns, `46s` vs `77s` wall); tiled PNGs (`<=8,000 px`) + `coverage` recipe vs `3` `unsafe`.   |
| **[Live `nodejs.org`](benchmark/TASKS.md#t6-live-httpsnodejsorgen-interactive-search--download-user-events--cdp-runtime-metrics)**           | **`4.26s`** · **Sandboxed** | `6.53s` · `unsafe` JS     | **`1.53x` faster** (`17` vs `19` turns, `61.3k` vs `67.1k` tok); batched `⌘K` search, modal `Escape`, and CDP metrics.        |
| **[Live `react.dev`](benchmark/TASKS.md#t7-live-httpsreactdev-theme--search-user-events-api-understanding-and-cdp-axcoverage-audit)**        | **`5.06s`** · **Sandboxed** | `11.12s` · `unsafe` JS    | **`2.20x` faster** (`14` vs `21` turns, `53.8k` vs `74.4k` tok); inline `66`-ref snapshot, `600 B` AX `query`, & JS coverage. |

Use **Playwright** when you need cross-browser test suites across Firefox and WebKit. Use **Octocode Browser Tools** when an AI agent is driving, auditing, or debugging web apps in Chrome. [Benchmark tasks](benchmark/TASKS.md) · [Full benchmark comparison](benchmark/COMPARISON.md)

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
| **1-call `{ op: "webmcp" }` in `run`**   | Available in **all presets** (`slim`, `research`, `full`): omit `name` to list tools + `inputSchema`, or pass `name` + `input` (`$step`/`$event` refs supported) to invoke over `WebMCP.invokeTool`.      |
| **Session-aware consent & form rules**   | Page tools inherit the active login session: outputs are marked `untrustedContent: true`, non-`readOnlyHint` / `consequentialHint` tools require `acknowledge: true`, and manual forms report `prefilled`. |
| **HTTP agent discovery in MCP prompt**   | Server `instructions` index `/.well-known/agent-card.json` (A2A v1.0), `/.well-known/mcp.json`, `/.well-known/agents.json` (Arazzo), `/.well-known/ard.json`, `/llms.txt`, `/agents.txt`, & `/robots.txt`. |

---

## Complete feature matrix

### 1. Browser execution, long flows, and smart pagination

| Capability                              | What is included                                                                                                                                                                                                 | Guide                                      |
| --------------------------------------- | ---------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | ------------------------------------------ |
| **16-op `run` plans**                   | `goto`, `history` (`back`/`forward`), `reload`, `act` (`13` actions), `wait`, `extract`, `webmcp`, `evaluate`, `cdp`, `protocol`, `listen`, `waitEvent`, `readStream`, `snapshot`, `screenshot`, `pdf`.          | [Browser plans](docs/browser-execution.md) |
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

## Tools and presets

Pick the preset that matches how much surface you want the model to load:

| Preset                     | Tools | Best for                                                     | What is included                                                                                                                  |
| -------------------------- | ----: | ------------------------------------------------------------ | --------------------------------------------------------------------------------------------------------------------------------- |
| **`slim`**                 |     4 | Fast everyday UI, WebMCP & reading (`2,913` tok)             | `open` (headless isolated by default; approved `cookies` + `Octocode🐙` group when signed in), `run`, `query`, `cleanup`          |
| **`research`** _(default)_ |     8 | UI + WebMCP + unified `tabs` + live CDP (`4,368` tok)        | `slim` + `tabs` (list tabs or manage `'Octocode🐙'` & private groups), `protocol`, `cdp`, `schema`                                |
| **`full`**                 |     9 | Full DevTools suite, `dev-check` & 29 recipes (`4,878` tok)  | `research` + `check` (29 recipes: `dev-check`, `coverage`, `webmcp-tools`, `source-map`, `storage-dump`, `trace-capture`, & more) |

Switch presets by adding `"--mcp", "--preset", "slim"` (or `"full"`) to your MCP `args`, or opt in to specialist tool groups (`capture` -> `check`, `flows` -> `flow`, `data` -> `session,script`, `devtools` -> `proxy,helper,skill`) onto any preset with `"--mcp", "--tools", "capture,flows"`. Every tool and CLI-only shortcut (`dev-check`, `snapshot`, `screenshot`, `cookies`, `targets`, `group`, `artifact`) also runs directly from `/cli`. [CLI inputs and MCP flags](docs/mcp-cli.md) · [Choosing the right tool](docs/intents.md)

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
npx -y @octocodeai/octocode-browser-tools dev-check --url http://127.0.0.1:3000 --wait-until networkIdle --json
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
