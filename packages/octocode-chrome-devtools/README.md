# @octocodeai/octocode-chrome-devtools

Give your AI coding agent eyes and hands in Chrome. **Octocode Chrome DevTools** connects Claude Code, Cursor, Codex, Gemini, Windsurf, or your terminal to live Chrome over the Chrome DevTools Protocol (CDP) — so your agent can drive real UI flows, inspect network and runtime state, trace console errors back to your local TypeScript source, and clean up after itself automatically.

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

## Comparison with `@playwright/mcp`

Use **Playwright** when you need cross-browser test suites across Firefox and WebKit. Use **Octocode Chrome DevTools** when an AI coding agent is driving, researching, or debugging web apps in Chrome.

| What matters to you & your agent             | Octocode Chrome DevTools                                                                                          | Playwright MCP (`@playwright/mcp`)                                                 |
| -------------------------------------------- | ----------------------------------------------------------------------------------------------------------------- | ---------------------------------------------------------------------------------- |
| **Core workflow**                            | **Agentic UI driving + deep DevTools & source-map debugging**                                                     | Interactive browser automation & test scripting                                    |
| **Multi-step flows (login → form → verify)** | **1 turn** (`run` batches steps, waits, frames & extraction in `~0.4s`)                                           | **5–10 turns** (one LLM round-trip per click, fill, and read)                      |
| **Tool schema token cost on connect**        | **`~2.4k` tokens** (`slim`) · **`~4.1k` tokens** (`research` default)                                             | **`~13k+` tokens** (25–35 individual action tools loaded upfront)                  |
| **Reply token discipline**                   | **Compact summaries (`~490` tok)**; large captures stay on disk behind `query`                                    | Full accessibility trees echoed into chat after actions                            |
| **Session & credential UX**                  | **Fresh isolated tab by default**; ask-first domain cookies + purple **`Octocode🐙`** group when signed in        | Automation window or full profile attach; no visual Chrome tab grouping            |
| **Frontend error → code attribution**        | **Built-in `dev-check` + ECMA-426 source maps** map minified stacks to local `.ts`/`.tsx`                         | Console text only; no source-map stack resolution                                  |
| **Deep Chromium inspection**                 | **Closed** shadow DOM, JS/CSS byte coverage, V8 heap snapshots, WebSocket/SSE frames, all **59 live CDP domains** | Open DOM & basic network list; no closed shadow roots, coverage, or heap snapshots |
| **Sandbox & process cleanup**                | Loopback-only `node --permission` sandbox, per-port locks, **auto process-group + profile cleanup**               | Unsandboxed host process                                                           |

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
| **`slim`**                 |     5 | Fast everyday UI driving & reading (`~2.4k` tok)            | `open` (fresh browser by default; approved cookies + `Octocode🐙` group when signed in), `run`, `query`, `skill`, `cleanup` |
| **`research`** _(default)_ |    10 | UI driving + multi-tab groups + live CDP (`~4.1k` tok)      | `slim` + `targets`, `group`, `protocol`, `cdp`, `schema`                                                                    |
| **`full`**                 |    18 | Full DevTools suite, audits, flows & sessions (`~6.8k` tok) | `research` + `dev-check`, `check` (28 recipes), `flow` (41 flows), `cookies`, `session`, `proxy`, `script`, `helper`        |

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
