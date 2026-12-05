# @octocodeai/octocode-browser-tools

**Chrome MCP and CLI built for AI agents.** Connects Claude Code, Cursor, Codex, Gemini, Windsurf, or your terminal to Chrome over the [Chrome DevTools Protocol (CDP)](https://chromedevtools.github.io/devtools-protocol/) with one unified 15-tool surface (`5,208` `tools/list` tokens, zero presets): batched `run` plans, `wait`, **WebMCP**, 41 `flow`s, 29 DevTools `check` recipes, pure-MCP `query` pagination, ECMA-426 source maps, 59-domain live CDP, and **`Octocode🐙`** personal-Chrome isolation.

[Built for agents](#chrome-mcp-built-for-agents) · [Quick start](#quick-start) · [Benchmarks](#benchmarks) · [CDP](#full-chrome-devtools-protocol-cdp-support) · [WebMCP](#webmcp-and-web-agent-discovery) · [Features](#complete-feature-matrix) · [Modes](#how-a-session-works) · [15 tools](#unified-15-tool-surface) · [Skill](#agent-skill) · [Checks](#browser-checks)

---

## Chrome MCP built for agents

| QA-runner MCP bottleneck | Octocode Browser Tools |
| --- | --- |
| **Click-by-click LLM ping-pong** | **`run` & `flow`** batch navigation, verified locators, `<iframe>` steps, uploads, `optional: "break"` loops, and postconditions in one call. |
| **Multi-MB context dumps & disk `.yml` pointers** | **Pure-MCP `query` + `SNAPSHOT_OUTLINE`** inline small replies (`<= 6 KB`) and filter HARs, CSVs, and `8.7k`-node AX trees with `0` host file reads. |
| **`browser_run_code_unsafe` escapes** | **[Live CDP](#full-chrome-devtools-protocol-cdp-support) + 29 `check` recipes** cover coverage, source maps, metrics, and virtual time inside a `node --permission` sandbox. |
| **Unscoped personal-Chrome attach** | **Headless isolated default; consent-gated `Octocode🐙`** confines personal-Chrome tabs to a visible purple group and hides personal tabs. |

---

## Quick start

Requires **Chrome** (or Chromium) and **Node.js 24.15+**. Start from your project root:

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

- _"Open `http://localhost:3000`, walk through checkout, and trace why submit fails to our TypeScript source."_
- _"Paginate through the audit table, filter `CRITICAL` rows, and measure unused JS and CSS bytes."_
- _"Open GitHub in my default Chrome (ask me first) and summarize the failing checks on PR #42."_

---

## Benchmarks

> **Summary — Overall Winner: Octocode Browser Tools** (`T1`–`T17` suite: `11` local apps in [site.mjs](benchmark/site.mjs) + `6` live sites; `0` skills, [full ledger](benchmark/COMPARISON.md))
> - **Quality & safety — Octocode:** **`170 / 170` (`100%`)** across `T1`–`T17` (`34 / 34` + WebMCP vs `33 / 34` on `T1`–`T8`), **`17 / 17` sandboxed (`0` unsafe JS escapes vs `37` `browser_run_code_unsafe` calls & `3` leaked Chrome processes on Playwright)**, **`0` disk `Read`s** (`100%` pure MCP).
> - **Speed — Octocode:** **`3.60x` faster** MCP exec (`61.3s` vs `220.7s`) and **`-29.5%` wall time** (`7/8` tasks) on `T1`–`T8`; **`0.63x` median (`0.74x` geomean) per-call latency** across `T1`–`T17` (`12/17` tasks; **`4.21x` faster** on `7.5 MB` ECMAScript `T16`; **`2.14x`/call** on `flash`).
> - **Tokens — Octocode:** **`-16.4%` to `-20.8%` uncached**, **`-14.3%` to `-27.4%` cached** (`-256k` to `-851k` `cache_read` tok), **`-14.4%` to `-16.8%` billed cost** on declarative MCP runs (`T1`–`T8` frontier & `T1`–`T7` `flash`).

| Pillar · Metric | Octocode (`v0.1.0`) | `@playwright/mcp` | Winner |
| --- | --- | --- | --- |
| **Quality · Checks passed** | `██████████` **`170 / 170` (`T1`–`T17`) · `34 / 34` (`T1`–`T8`)** | `█████████░` `170 / 170` · `33 / 34` (`97%`) | **Octocode** (`+WebMCP`) |
| **Quality · Safe tasks (`0` unsafe JS)** | `██████████` **`17 / 17` (`0` unsafe, `0` leaks)** | `██░░░░░░░░` `3 / 17` (`37` unsafe, `3` leaks) | **Octocode** (`0` escapes) |
| **Speed · Browser / MCP exec** _(lower)_ | `███░░░░░░░` **`61.3 s` (`T1`–`T8`) · `0.63x`/call (`T1`–`T17`)** | `██████████` `220.7 s` · `1.00x` (`1,379 ms`/call) | **Octocode** (`3.60x` · `12/17`/call) |
| **Speed · Wall time & turns** _(lower)_ | `███████░░░` **`24.4m` · `95` turns (`T1`–`T8`)** | `██████████` `34.6m` · `110` turns (`T1`–`T8`) | **Octocode** (`-29.5%`, `7/8` tasks) |
| **Tokens · Uncached input** _(lower)_ | `████████░░` **`142.2k` tok (`T1`–`T8`)** | `██████████` `179.4k` tok (`T1`–`T8`) | **Octocode** (`-20.8%` · `-16.4%` `flash`) |
| **Tokens · Cached `cache_read`** _(lower)_ | `████████░░` **`1.53M` tok (`T1`–`T8`)** | `██████████` `1.78M` tok (`T1`–`T8`) | **Octocode** (`-14.3%` · `-27.4%` `flash`) |
| **Tokens · Billed & output** _(lower)_ | `████████░░` **`398.9k` (`34.6k` out)** | `██████████` `479.1k` (`40.4k` out) | **Octocode** (`-16.8%` cost) |
| **Tokens · Payload & `Read`s** _(lower)_ | `█████░░░░░` **`55.2k` (`0` Reads)** | `██████████` `116.8k` (`17` Reads) | **Octocode** (`2.11x` leaner) |

| Benchmark (`T1`–`T8` frontier + `T9`–`T17` stress) | Quality & Safety | Speed (Wall / MCP) | Tokens / Highlights | Winner |
| --- | --- | --- | --- | --- |
| **`T1` · Checkout + `iframe` + CSV** | **Octocode** (`0` vs `1` unsafe) | Split (`178s` vs `181s` wall; `12` turns R4b) | PW (`38k` vs `48k`; **Octo** on `flash`) | **Split** |
| **`T2` · `320`-link DOM + `120` rows** | Tie (`5/5`, `0` vs `4` `Read`s, `0` vs `1` unsafe) | **Octocode** (`124s` vs `150s` · `631` vs `712 ms`/call) | **Octocode** (`42k` vs `112k` · `123k` vs `349k` cached) | **Octocode** |
| **`T3` · Minified crash + source map** | **Octocode** (`0` vs `1` unsafe & `1` Chrome leak on R4) | Split (`5` vs `10` turns R4; PW `179s` vs `182s` R-A) | PW (`34k` vs `50k` R-A; **Octo** fewer `cache_read` R4) | **Split** |
| **`T4` · Shadow + WebMCP + `30s` clock** | **Octocode** (`+WebMCP`, `0` vs `2` unsafe) | **Octocode** (`1.8s` vs `183s` R-A · `2.00s` vs `2.79s` R4) | **Octocode** (`36k` vs `55k` · `110k` vs `267k` cached) | **Octocode** |
| **`T5` · `14,000 px` PNG + coverage** | **Octocode** (`0` vs `1–3` unsafe, tiled `<= 8,000 px`) | **Octocode** (`149s` vs `203s` · `2.41s` vs `4.38s` R4) | **Octocode** (`40k` vs `48k` · `-38%` `flash`) | **Octocode** |
| **`T6` · Live `nodejs.org` + metrics** | **Octocode** (`0` vs `1–4` unsafe, `0` err) | **Octocode** (`184s` vs `223s` · `16.11s` vs `17.12s` R4) | **Octocode** (`57k` vs `76k` · `216k` vs `321k` cached) | **Octocode** |
| **`T7` · Live `react.dev` + AX/JS** | **Octocode** (`0` vs `3–4` unsafe) | **Octocode** (`252s` vs `425s` R-A · `49.3s` vs `60.9s` R4) | **Octocode** (`$0.1035` vs `$0.1063` R4 · `-33%` `flash`) | **Octocode** |
| **`T8` · `5,000`-row virtual grid** | **Octocode** (`0` vs `3` unsafe & `1` Chrome leak R4) | **Octocode** (`7.53s` vs `12.01s` R4 · `260s` vs `277s` R-A) | Split (`180k` vs `186k` cached; `49k` vs `46k`) | **Octocode** |
| **`T9`–`T17` · Kanban, OOPIF, `1.6`–`7.5 MB` DOMs, `4` paginations, `12` `isTrusted` stations, `50`-page crawl** | **Octocode** (`90/90` both; **`9/9` sandboxed vs `2/9`** — `23` PW `unsafe` calls + `1` leak) | **Octocode** faster/call on `7/9` (`T16` ECMAScript **`5.91s` vs `24.90s`**, `4.21x`; `T14` `14.1s` vs `18.6s`; `T15` `8.0s` vs `10.8s`; `T17` `10.1s` vs `14.6s`) | Won turns on declarative `T10` (`20` vs `21`), `T14` (`11` vs `13`), `T16` (`6` vs `9` & lower cost); PW collapsed loops via `unsafe` JS | **Octocode** (Safety & Engine) |

Use **Playwright** for Firefox/WebKit suites or unsandboxed inline Playwright scripting (`browser_run_code_unsafe`); use **Octocode Browser Tools** when an agent drives, audits, or debugs Chrome inside a strict sandbox. [Local benchmark app (`site.mjs`)](benchmark/site.mjs) · [MCP wire harness (`mcp-driver.mjs`)](benchmark/mcp-driver.mjs) · [Full benchmark comparison](benchmark/COMPARISON.md) · [Behavioral skill checks (`B1`–`B6`)](../octocode-benchmark/BROWSER.md)

---

## Full Chrome DevTools Protocol (CDP) support

`protocol` reflects your installed Chrome's `/json/protocol` (`59` domains in Chrome `158`), validates parameters locally while staying forward-compatible, auto-enables prerequisite domains (`DOM` → `CSS`), routes `cdp` (`scope: "auto"`) across `page` and `browser` sockets, chains `{"$step": 1, "pointer": "..."}` / `{"$event": "id", "pointer": "..."}` outputs, and gates destructive/cookie/spoofing calls behind `acknowledge: true`. [CDP protocol & routing](docs/cdp-protocol.md) · [All 59 CDP domains](docs/cdp-domains.md)

---

## WebMCP and web agent discovery

Fresh `open` launches enable `--enable-features=WebMCP`, surfacing tools from the `WebMCP` CDP domain, `document.modelContext`, and `form[toolname][tooldescription]` in `open`, `run`, `snapshot` (`[WEBMCP]`), and `dev-check`. Call `{ op: "webmcp", name, input }` in `run` (non-`readOnlyHint` tools require `acknowledge: true` and mark replies `untrustedContent: true`). Server `instructions` also index `/.well-known/{agent-card,mcp,agents,ard}.json`, `/llms.txt`, `/agents.txt`, and `/robots.txt`.

---

## Complete feature matrix

| Area | Capabilities | Guide |
| --- | --- | --- |
| **`run` plans & `wait`** | 16 ops (`goto`, `history`, `reload`, `act` incl. `rightclick`/`holdMs`/`upload`/`drag`, `wait`, `extract`, `webmcp`, `evaluate`, `cdp`, `protocol`, `listen`, `waitEvent`, `readStream`, `snapshot`, `screenshot`, `pdf`), inline/OOPIF `frame`s, prerender rebinding. | [Browser plans](docs/browser-execution.md) · [Recovery](docs/recovery.md) |
| **41 `flow`s & 29 `check`s** | `paginate-list`, `virtual-clock`, touch/IME/drop gestures, `dev-check`, ECMA-426 `source-map`, JS/CSS `coverage`, `trace-capture`, `heap-snapshot`, `<= 8,000 px` `page-screenshot`, pierced `page-html`. | [Flows](docs/flows.md) · [Checks](docs/cdp-checks.md) · [Source maps](docs/scripts-and-sourcemaps.md) |
| **Network, storage & `query`** | Redacted `observe.network`, `routeFromHar`, WS/SSE `network-events`, `storage-dump`, `downloads`, domain-confirmed `cookies`, SHA-256-pinned `query` row and byte/UTF-16 windows. | [Storage & network](docs/storage-and-network.md) · [Evidence](docs/evidence-files.md) |
| **Isolation, stealth & proxy** | Headless default, purple **`Octocode🐙`** tab isolation, private `BrowserContext`s, `allowOrigins`, `emulation`, opt-in `stealth`, token-gated `proxy`, `node --permission` warm workers. | [Tabs & policy](docs/tabs-and-policy.md) · [Launch & stealth](docs/launch-stealth.md) · [Proxy](docs/cdp-proxy.md) |

---

## How a session works

| Workload | Browser mode |
| --- | --- |
| **UI checks, `localhost`, CI, public pages** | **Headless isolated** (`open` `{ url }` — default background Chrome, auto-cleaned on exit). |
| **Signed-in personal Chrome (Passkeys, DBSC, SSO)** | **Default Chrome** (`open` `{ url, defaultBrowser: true, acknowledge: true }`) — visible purple **`Octocode🐙`** group, hides personal tabs, preserves browser on `cleanup` (`chrome://inspect/#remote-debugging` or bundled `extension/` for full CDP; macOS JXA runs `goto` + `evaluate`). |
| **Live visual run or domain cookie import** | **Visible isolated** (`open` `{ url, headless: false }`; add `cookies: { domains: [...] }, acknowledge: true` to copy approved cookies). |

---

A host that owns browser cleanup across several MCP connections can start the server with
`--mcp --browser-lifetime=host`. Disconnect and shutdown still stop engine children and warm
workers, but leave Chrome available for the next connection. The host must call `cleanup`
when its work ends. Without this option (`--browser-lifetime=server`), the server cleans up
the isolated browsers it launched when it shuts down. Explicit `cleanup` works in either mode.

## Unified 15-tool surface

| Family | Tools | Purpose |
| --- | --- | --- |
| **Browser & tabs** | `open`, `tabs`, `cleanup` | Launch/attach isolated or `defaultBrowser` Chrome, manage tab groups, stop/prune session resources. |
| **Wait, plans & flows** | `wait`, `run`, `flow` | Timer or browser `wait`, 16-op `run` plans, and 41 parametrized `flow`s. |
| **DevTools & CDP** | `check`, `cdp`, `protocol`, `schema` | 29 `check` recipes, single `cdp` calls, live `protocol` reflection, and `schema` (inputs + 19 `topic` guides). |
| **Evidence & sessions** | `query`, `session`, `proxy`, `script`, `helper` | Lossless `query` pagination, `.octocode/browser/<id>` `session`s, loopback `proxy`, consent-gated `script`, offline `helper`s. |

[MCP & CLI reference](docs/mcp-cli.md) · [Choosing the right tool](docs/intents.md) · [Operating guide index](docs/operating.md#detailed-topics)

---

## Agent skill

```sh external=skill-install
npx -y @octocodeai/octocode-mcp skill install octocode-browser-tools --platform codex --project-dir .
```

Supports `codex`, `claude`, `cursor`, `copilot`, `gemini`, `opencode`, `pi`, or `all` (`--global` for user-wide install). Source: [`skills/octocode-browser-tools/SKILL.md`](skills/octocode-browser-tools/SKILL.md) · [Web research](docs/web-research.md)

---

## Use from the CLI or Node.js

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
closeChrome();
```

---

## Browser checks

Run `node tools/verify-browser.mjs --run` ([browser verification suite](docs/browser-verification.md)) to verify live Chrome navigation, frames/OOPIFs, tab groups, cookies, workers, network interception, and source maps. Engine ownership, execution lanes, and trust boundaries live in [ARCHITECTURE.md](ARCHITECTURE.md).
