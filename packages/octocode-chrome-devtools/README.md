# @octocodeai/octocode-chrome-devtools

**A Chrome MCP built from the ground up for AI agents** — not a human QA test runner wrapped in MCP. **Octocode Chrome DevTools** connects Claude Code, Cursor, Codex, Gemini, Windsurf, or your terminal directly to Chrome over the Chrome DevTools Protocol (CDP), giving coding agents one-call UI plans, context-safe DOM and network inspection, TypeScript source-map attribution, and isolated personal-Chrome sessions.

[Built for agents](#chrome-mcp-built-for-agents) · [Quick start](#quick-start) · [Benchmarks](#benchmarks) · [How a session works](#how-a-session-works) · [Tools and presets](#tools-and-presets) · [Agent skill](#agent-skill)

---

## Chrome MCP built for agents

Most browser MCP servers bolt tool wrappers onto human QA runners designed for linear test scripts. Octocode is engineered specifically around how LLM coding agents plan, spend tokens, debug code, and share a developer's machine:

| Bottleneck in QA-runner MCPs                                 | How Octocode is built for agents                                                                                                                                                             |
| ------------------------------------------------------------ | -------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| **Click-by-click LLM ping-pong** (`5–10` turns per form)     | **One-call `run` plans** batch navigation, verified locators, `<iframe>` steps, custom uploads, postconditions, and structured extraction (`336 ms/call` warm engine).                       |
| **Context-window dumps** (`~3 MB` AX trees in chat/disk)     | **Landmark `SNAPSHOT_OUTLINE` + disk `query`** map `320`-link sidebars in one line and filter HARs, `8,700`-node AX trees, traces, and coverage in `~600 B` per query.                       |
| **`browser_run_code_unsafe` escapes** for DevTools work      | **59 policy-gated CDP domains + ECMA-426 source maps** map minified stacks to `.ts`/`.tsx`, pierce closed Shadow DOM, fast-forward clocks, and audit JS/CSS bloat (`0` unsafe host escapes). |
| **Unscoped personal-Chrome attach** (exposes every open tab) | **Headless by default; consent-gated `Octocode🐙`** locks signed-in sessions inside a visible purple **`Octocode🐙`** tab-strip group with an automated frame and hides personal tabs.       |

---

## Quick start

Requires **Chrome** (or Chromium) and **Node.js 24.15+**. Add the MCP server to your coding client and start it from your project root:

```json config
{
  "mcpServers": {
    "chrome": {
      "command": "npx",
      "args": ["-y", "@octocodeai/octocode-chrome-devtools"]
    }
  }
}
```

Then ask your agent in plain English:

- _"Open `http://localhost:3000`, walk through checkout, and tell me why the submit button fails."_
- _"Check console errors and 500 responses on our staging app and trace the stack back to our local source files."_
- _"Open GitHub with my login cookies (ask me first) and summarize the failing checks on PR #42."_

---

## Benchmarks

Evaluated head-to-head against `@playwright/mcp@0.0.86` across **[7 end-to-end web tasks](benchmark/TASKS.md)** — **5 deterministic SaaS web apps** ([benchmark/site.mjs](benchmark/site.mjs)) plus **2 live production websites** (**`nodejs.org`** and **`react.dev`**) — on Chrome `158` across `14` isolated medium-model (`flash`) sessions ([full methodology, wire ledgers, and reproduction scripts](benchmark/COMPARISON.md)).

### Performance, context, and safety scorecard

| Metric (`7` tasks, `35` ground-truth checks)  | Octocode Chrome DevTools (`v0.4.2`)      | Playwright MCP (`v0.0.86`)            | Result                                                          |
| --------------------------------------------- | ---------------------------------------- | ------------------------------------- | --------------------------------------------------------------- |
| **Factual accuracy**                          | `██████████` **`70 / 70` (`100%`)**      | `██████████` **`70 / 70` (`100%`)**   | Tied (`100%` across SaaS, `nodejs.org`, and `react.dev`)        |
| **Per-call engine speed** _(lower is faster)_ | `█████░░░░░` **`336 ms/call`**           | `██████████` `656 ms/call`            | **`2.14x` faster** (`0.47x` geomean; **`27.9s` vs `42.6s`**)    |
| **Cold `flash` input & turns** _(no skill)_   | `████████░░` **`382k` tok (`99` turns)** | `██████████` `457k` tok (`117` turns) | **`16.4%` leaner & `18` fewer turns** (`781k` vs `913k` billed) |
| **Connect schema (`slim` / `research`)**      | `█████░░░░░` **`2,636` / `4,388` tok**   | `██████████` `5,300` tok              | **`50%` / `17%` smaller** upfront tool surface                  |
| **Sandboxed tasks (`0` unsafe host code)**    | `██████████` **`7 / 7` (`100%`)**        | `████░░░░░░` `3 / 7` (`43%`)          | **`0` vs `6` `browser_run_code_unsafe` escapes**                |
| **`react.dev` `8,742`-node AX audit**         | `█░░░░░░░░░` **`~600 B` (`query`)**      | `██████████` `~3 MB` (`+30` reads)    | Disk-backed pagination keeps model context clean                |

```mermaid
xychart-beta
    title "Served MCP schema tokens on connect (lower is leaner)"
    x-axis ["Octocode slim (5)", "Octocode research (10)", "Playwright MCP (25)", "Octocode full (18)"]
    y-axis "estimated tokens (chars / 4)" 0 --> 7500
    bar [2636, 4388, 5300, 7101]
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

Use **Playwright** when you need cross-browser test suites across Firefox and WebKit. Use **Octocode Chrome DevTools** when an AI agent is driving, auditing, or debugging web apps in Chrome. [Benchmark tasks](benchmark/TASKS.md) · [Full benchmark comparison](benchmark/COMPARISON.md)

---

## How a session works

```mermaid
flowchart LR
  user["You + Coding Agent"] --> mode{"Needs user credentials?"}
  mode -- "No (most flows)" --> fresh["Fresh Isolated Browser / Tab"]
  mode -- "Yes (ask user first)" --> octo["Approved Cookies / Attach + Purple Octocode🐙 Group"]
  fresh --> plan["One-Turn Browser Plan (navigate, act, frames, SPA history, snapshot)"]
  octo --> plan
  plan --> clean["Local Evidence on Disk (.octocode/) + Auto Chrome Cleanup"]
```

1. **Headless fresh browser by default (most flows)** — Everyday tasks (`localhost`, public pages, UI checks, bug reproductions, audits) run quietly in a clean, headless isolated Chrome right away with zero window popups or tab-group clutter (pass `headless: false` whenever you want to watch a visible window).
2. **Non-headless `Octocode🐙` session for your default Chrome or credentials** — When a task needs your signed-in browser, `defaultBrowser: true` is **always visible (non-headless)**, asks your permission first, and isolates agent tabs under **`Octocode🐙`**:
   - **Open your default Chrome automatically** (`defaultBrowser: true, acknowledge: true`): connects to your personal Chrome automatically (through the bundled `extension/` bridge, `DevToolsActivePort`, or macOS Chrome Scripting), **always** places agent tabs inside the purple **`Octocode🐙`** tab-strip group, hides and protects your personal tabs outside **`Octocode🐙`**, and preserves your browser on `cleanup`.
   - **Or import approved cookies into an isolated Chrome** (`cookies: { domains: [...] }, acknowledge: true`, plus `headless: false` when visible): copies cookies **only** for approved domains into a purple **`Octocode🐙`** tab-strip group without printing cookie values into chat.
3. **Complete user journeys in one turn** — Instead of burning 8 chat turns clicking one element at a time, the agent batches navigation, form fills, same-origin and cross-origin `<iframe>` steps, SPA route changes, `back`/`forward` history, snapshots, and screenshots into one `run` call that stops immediately if a step fails.
4. **Keeps large data out of your context window** — HAR traffic, DOM snapshots, source maps, and traces live on disk under `.octocode/octocode-chrome-devtools/tmp/` and are filtered on demand with `query`, keeping replies small and fast.
5. **Smart CDP & zero-orphan Chrome lifecycle** — Every call opens a fresh, crash-aware CDP WebSocket inside a loopback-only `node --permission` warm sandbox (`~7–21 ms` warm dispatch) and closes it cleanly so listeners and overrides never leak across calls. Calling `cleanup` or disconnecting MCP automatically closes browsers and temporary profiles launched by the session.

| Task shape                                                    | Recommended browser mode & tool                                                                                                   |
| ------------------------------------------------------------- | --------------------------------------------------------------------------------------------------------------------------------- |
| **Everyday UI checks, `localhost`, CI, public pages, audits** | **Headless isolated** (`open` `{ url }` — default, quiet background, no tab group) + `dev-check`, `run`, or `check`               |
| **Default user / admin signed-in Chrome (always visible)**    | **Default user Chrome** (`open` `{ url, defaultBrowser: true, acknowledge: true }` — non-headless) + **`Octocode🐙`**             |
| **Watch live UI or sign in inside a clean visible window**    | **Visible isolated** (`open` `{ url, headless: false }`; add `cookies` + `acknowledge: true` for purple **`Octocode🐙`**) + `run` |
| **Touch/IME/drop gestures, secret forms, or repeated steps**  | **Named `flow`** (41 built-ins + `flow save` workspace templates, or splice into `run`)                                           |

---

## What your agent can do

| When you want to...                            | How Octocode handles it                                                                                                                                                           | Deep guide                                                                             |
| ---------------------------------------------- | --------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | -------------------------------------------------------------------------------------- |
| **Walk through a multi-page or SPA flow**      | Navigates, interacts with verified controls across pages and iframes, checks postconditions, and captures before/after screenshots in one `run` plan.                             | [Browser plans](docs/browser-execution.md)                                             |
| **Debug a broken local or staging page**       | `dev-check` loads the URL, captures console errors, uncaught exceptions, failed/4xx/5xx requests, and a screenshot, and resolves original source lines.                           | [Checks & recipes](docs/cdp-checks.md) · [Source maps](docs/scripts-and-sourcemaps.md) |
| **Inspect network, APIs, WebSockets, or SSE**  | Records HAR logs across the page, iframes, and workers; replays offline/hybrid HAR files (`routeFromHar`); captures SSE/WebSocket frames; simulates offline/slow 3G or API mocks. | [Storage & network](docs/storage-and-network.md)                                       |
| **Audit performance, CSS/JS bloat, or memory** | Captures V8 JavaScript and Blink CSS unused-byte coverage, Chromium timeline traces, and heap snapshots without blowing up chat context.                                          | [Coverage & traces](docs/coverage-trace-flags.md)                                      |
| **Reuse proven interactions**                  | Ships with **41 built-in flows** (forms, keyboard/IME, touch/drag, virtual clock, BFCache, accessibility & performance audits, dark mode/mobile emulation) plus custom flows.     | [Reusable flows](docs/flows.md)                                                        |
| **Use brand-new Chrome capabilities**          | `protocol` discovers the installed Chrome's live CDP methods and types on the fly so the agent never guesses stale parameters.                                                    | [CDP protocol](docs/cdp-protocol.md) · [Saved evidence](docs/evidence-files.md)        |

---

## Tools and presets

Pick the preset that matches how much surface you want the model to load:

| Preset                     | Tools | Best for                                                    | What is included                                                                                                            |
| -------------------------- | ----: | ----------------------------------------------------------- | --------------------------------------------------------------------------------------------------------------------------- |
| **`slim`**                 |     5 | Fast everyday UI driving & reading (`2,636` tok)            | `open` (fresh browser by default; approved cookies + `Octocode🐙` group when signed in), `run`, `query`, `skill`, `cleanup` |
| **`research`** _(default)_ |    10 | UI driving + multi-tab groups + live CDP (`4,388` tok)      | `slim` + `targets`, `group`, `protocol`, `cdp`, `schema`                                                                    |
| **`full`**                 |    18 | Full DevTools suite, audits, flows & sessions (`7,101` tok) | `research` + `dev-check`, `check` (28 recipes), `flow` (41 flows), `cookies`, `session`, `proxy`, `script`, `helper`        |

Switch presets by adding `"--mcp", "--preset", "slim"` (or `"full"`) to your MCP `args`, or add specific capabilities onto the default preset with `"--mcp", "--tools", "dev-check,check"`. [CLI inputs and MCP flags](docs/mcp-cli.md) · [Tabs, groups, and privacy](docs/tabs-and-policy.md)

---

## Agent skill

Install the `octocode-chrome-devtools` skill so your coding agent uses simple isolated browsers for everyday work, asks before touching credentials (grouping credentialed sessions under **`Octocode🐙`**), batches multi-step plans, and queries saved captures cleanly:

```sh external=skill-install
npx -y octocode-mcp skill install octocode-chrome-devtools --platform codex --project-dir .
```

Replace `codex` with `claude`, `cursor`, `copilot`, `gemini`, `opencode`, or `pi` (comma-separated, or pass `--global` to install across all projects). The skill is also bundled inside this package at `skills/octocode-chrome-devtools/SKILL.md`. [Operating guide index](docs/operating.md#detailed-topics) · [Error recovery](docs/recovery.md)

---

## Use from the CLI or Node.js

Every MCP tool is also available directly from your terminal (`/cli` is optional) or as a typed JavaScript runtime:

```sh
npx -y @octocodeai/octocode-chrome-devtools --help
npx -y @octocodeai/octocode-chrome-devtools dev-check --url http://127.0.0.1:3000 --wait-until networkIdle --json
```

```js
import {
  chrome,
  closeChrome,
} from '@octocodeai/octocode-chrome-devtools/runtime';

await chrome.open({ url: 'https://example.org' });
// ... drive plans or run checks ...
closeChrome(); // stops warm workers and closes any isolated Chrome this process launched
```

---

## Browser checks

Maintainers can run the end-to-end [browser verification suite](docs/browser-verification.md) (`node tools/verify-browser.mjs --run`) against a live Chrome installation to verify navigation, inline frames and OOPIFs, tab groups, cookies, workers, network interception, and source maps. Internal design details live in [ARCHITECTURE.md](ARCHITECTURE.md).
