# Octocode Browser Tools

Browser MCP server and CLI for AI agents (`@octocodeai/octocode-browser-tools`). Drive, audit, and debug Chrome, remote cloud browsers, Firefox, and macOS Safari through one unified 15-tool surface with batched plans, live Chrome DevTools Protocol access, WebMCP, and strict sandboxing.

[Quick start](#quick-start) · [Benchmarks](#benchmarks) · [Tools](#tools-and-capabilities) · [Session modes](#how-a-session-works) · [Skill](#agent-skill)

## Quick start

Requires **Node.js 24.15+** and **Chrome** (or Chromium). One package serves both interfaces: piped bare invocation (or `--mcp`) runs the stdio MCP server; passing a command runs the CLI. Start from your project root so captures stay under git-ignored `.octocode/`.

### Connect an MCP client

Add to your MCP client configuration (Claude Code, Cursor, Codex, Windsurf, or Gemini):

```json
{
  "mcpServers": {
    "octocode-browser-tools": {
      "command": "npx",
      "args": ["-y", "@octocodeai/octocode-browser-tools"]
    }
  }
}
```

Ask your agent to verify the connection:

> _"Open `https://example.org`, extract the main heading and links, and close the browser when done."_

### Run from the CLI

```sh
npx -y @octocodeai/octocode-browser-tools --help
npx -y @octocodeai/octocode-browser-tools check --recipe dev-check --options '{"DEV_URL":"https://example.org"}' --json
```

## Benchmarks

Measured head-to-head against **`@playwright/mcp`** on Chrome (`0` preloaded skills, `0` repository reads).

**Bottom line:** For sandboxed AI agents driving, auditing, or debugging live pages, **Octocode Browser Tools is faster, safer, and leaner** — `0` unsandboxed host JS escapes, `0` leaked Chrome processes, `3.6x` faster MCP execution, and `71.5x` smaller wire payloads on the 10-challenge wire suite. `@playwright/mcp` only uses fewer turns/tokens when the model collapses multi-step loops into unsandboxed `browser_run_code_unsafe` Node.js scripts (`37` calls across `14/17` tasks), or when you need headless Linux/Windows WebKit.

```text
Octocode Browser Tools vs @playwright/mcp (Chrome 158)

Core Correctness (8q)     Octocode   ██████████████████████  34/34    (100% · +WebMCP)
(higher is better)        Playwright █████████████████████░  33/34    (97% · no WebMCP)

Unsafe Host JS (17q)      Octocode   ░░░░░░░░░░░░░░░░░░░░░░   0       (0 escapes)
(lower is better)         Playwright ██████████████████████  37       (82.4% of scenarios)

Off-Wire Disk Reads (8q)  Octocode   ░░░░░░░░░░░░░░░░░░░░░░   0       (pure MCP; 1 vs 30 on flash)
(lower is better)         Playwright ██████████████████████  17       (283.3 KB .yml dumps)

Core MCP Exec Time (8q)   Octocode   ██████░░░░░░░░░░░░░░░░  61.3 s   (3.60x faster)
(lower is better)         Playwright ██████████████████████ 220.7 s

Core Wall Time (8q)       Octocode   ███████████████░░░░░░░  24.4 m   (-29.5% · 7/8 faster)
(lower is better)         Playwright ██████████████████████  34.6 m

Core Tokens Excl. Cache   Octocode   ██████████████████░░░░ 176.8k    (-19.6% · cached: 1.53M, -14.3%)
(new + output, 8q)        Playwright ██████████████████████ 219.8k    (cached: 1.78M)

Flash Tokens Excl. Cache  Octocode   ███████████████████░░░ 440.0k    (-12.9% · cached: 2.26M, -27.4%)
(new + output, 7q)        Playwright ██████████████████████ 505.3k    (cached: 3.11M)

Wire Suite MCP Calls      Octocode   ██████████░░░░░░░░░░░░  15       (2.1x fewer · 10/10 pass)
(10 challenges, lower)    Playwright ██████████████████████  32       (9/10 pass · 7 unsafe)

Wire Suite Payload (tok)  Octocode   ▏░░░░░░░░░░░░░░░░░░░░░  12.4k    (71.5x smaller)
(10 challenges, lower)    Playwright ██████████████████████ 886.8k
```

### Agent benchmark (11 local apps + 6 live sites, `v0.1.0` vs `@playwright/mcp`)

`64` paired cold LLM trials across 3 evaluation rounds plus `4` verification reruns (`68` total).

| Metric | Octocode Browser Tools | `@playwright/mcp` | Difference |
| --- | ---: | ---: | --- |
| **Correctness (core suite + WebMCP)** | **`34 / 34`** (`100%`) | `33 / 34` (`97%`) | Octocode (+WebMCP) |
| **Correctness (full 17-task suite)** | **`170 / 170`** (`100%`) | `170 / 170` (`100%`) | Tie |
| **Unsandboxed host JS escapes** _(lower)_ | **`0`** (`17/17` safe) | `37` (`3/17` safe) | **Octocode (`0` escapes)** |
| **Leaked Chrome processes** _(lower)_ | **`0`** | `3` | **Octocode (`0` leaks)** |
| **MCP execution time (core suite)** _(lower)_ | **`61.3 s`** | `220.7 s` | **`3.6x` faster** |
| **End-to-end wall time (core suite)** _(lower)_ | **`24.4 min`** (`95` turns) | `34.6 min` (`110` turns) | **`-29.5%` wall time** |
| **Uncached input tokens (core suite)** _(lower)_ | **`142.2k`** | `179.4k` | **`-20.8%` tokens** |
| **Billed-equiv tokens (frontier / Flash)** _(lower)_ | **`398.9k` / `781.4k`** | `479.1k` / `912.6k` | **`-16.8%` / `-14.4%`** |
| **Off-wire disk `Read`s (frontier / Flash)** _(lower)_ | **`0` / `1`** | `17` / `30` | **Pure MCP (`0` `.yml` dumps)** |
| **Full 17-task Sonnet run (with PW `unsafe`)** | `209` turns · `842.1 s` · `$2.48` (`0` unsafe) | **`160` turns · `629.6 s` · `$1.49`** (`37` `unsafe`) | Trade-off: PW uses `unsafe` JS |

### 10-challenge wire suite (deterministic non-LLM, `v0.2.0` vs `@playwright/mcp@0.0.86`)

Run live over stdio JSON-RPC on all [10 head-to-head challenges](benchmark/QUESTIONS.md#5-10-head-to-head-mcp-challenges) against [site.mjs](benchmark/site.mjs) (1.6 MB DOM search, multi-hop Back/Forward, `nth` click, form + iframe + upload, drag + right-click, closed Shadow DOM + WebMCP, 4-page table, 5xx + source map, cookie redaction + private tab group, 14,000 px screenshot + coverage + 30 s virtual clock):

| Metric | Octocode (`v0.2.0`) | `@playwright/mcp` (`0.0.86`) | Difference |
| --- | ---: | ---: | --- |
| **Challenges passed** | **`10 / 10`** | `9 / 10` _(no WebMCP)_ | **Octocode (`+WebMCP`)** |
| **Total MCP calls** _(lower)_ | **`15`** | `32` | **`2.1x` fewer calls** |
| **Unsafe host JS calls** _(lower)_ | **`0`** | `7` (`70%` of tasks) | **Octocode (`0` escapes)** |
| **Total MCP execution time** _(lower)_ | **`11.4 s`** | `15.8 s` | **`1.4x` faster** |
| **Total wire payload (est. tokens)** _(lower)_ | **`12,396`** | `886,809` | **`71.5x` smaller** |
| **Connect `tools/list` schema** _(lower)_ | **`15` tools · `5,070` tok** | `25` tools · `5,300` tok | **`-4.3%` smaller schema** |

<details>
<summary><strong>Feature comparison &amp; per-scenario ledger</strong></summary>

| Capability | Octocode Browser Tools (`v0.2.0`) | `@playwright/mcp` |
| --- | --- | --- |
| Batched declarative `run` plans & 59 `flow`s | Built in (`16` ops, `optional: "break"`) | 1 action/call or `browser_run_code_unsafe` |
| Sandboxed execution | `node --permission` (`script` consent-gated) | Unsandboxed `browser_run_code_unsafe` |
| Large-DOM & evidence handling | Bounded `<= 6 KB` replies, `SNAPSHOT_FIND`, `query` | Writes `.yml` dumps to disk |
| Live CDP & DevTools audits | All `59` domains, `29` `check`s, ECMA-426 source maps | Requires `unsafe` JS |
| WebMCP & personal-Chrome isolation | `--enable-features=WebMCP`, purple `Octocode🐙` group | None / unscoped profile |
| Multi-engine support | Chrome, Firefox (BiDi), macOS Safari, remote CDP | Chromium, Firefox, WebKit (all OS) |

| Scenario | Quality & Safety | Speed (Wall / MCP) | Tokens / Highlights | Winner |
| --- | --- | --- | --- | --- |
| **Checkout + `iframe` + CSV** | Octocode (`0` vs `1` unsafe) | Split (`178s` vs `181s`; `12` turns post-fix) | PW (`38k` vs `48k` frontier; Octo on Flash) | Split |
| **`320`-link DOM + `120` rows** | Tie (`5/5`; `0` vs `4` Reads; `0` vs `1` unsafe) | Octocode (`124s` vs `150s`; `631` vs `712 ms`/call) | Octocode (`42k` vs `112k`) | Octocode |
| **Minified crash + source map** | Octocode (`0` vs `1` unsafe & `1` leak) | Split (`5` vs `10` turns Sonnet; `179s` vs `182s`) | PW (`34k` vs `50k`; Octo fewer cached on Sonnet) | Split |
| **Shadow + WebMCP + `30s` clock** | Octocode (`+WebMCP`, `0` vs `2` unsafe) | Octocode (`1.8s` vs `183s`; `2.0s` vs `2.8s`) | Octocode (`36k` vs `55k`) | Octocode |
| **`14,000 px` PNG + coverage** | Octocode (`0` vs `1–3` unsafe, tiled `<= 8,000 px`) | Octocode (`149s` vs `203s`; `2.4s` vs `4.4s`) | Octocode (`40k` vs `48k`; `-38%` Flash) | Octocode |
| **Live `nodejs.org` + metrics** | Octocode (`0` vs `1–4` unsafe, `0` err) | Octocode (`184s` vs `223s`; `16.1s` vs `17.1s`) | Octocode (`57k` vs `76k`) | Octocode |
| **Live `react.dev` + AX/JS** | Octocode (`0` vs `3–4` unsafe) | Octocode (`252s` vs `425s`; `49.3s` vs `60.9s`) | Octocode (`$0.1035` vs `$0.1063`; `-33%` Flash) | Octocode |
| **`5,000`-row virtual grid** | Octocode (`0` vs `3` unsafe & `1` leak) | Octocode (`7.5s` vs `12.0s`; `260s` vs `277s`) | Split (`180k` vs `186k` cached) | Octocode |
| **Stress suite (`9` scenarios)** | Octocode (`90/90`; `9/9` safe vs `3/9` — `20` PW `unsafe` + `1` leak) | Octocode faster/call on `6/9` (`4.21x` faster on 7.5 MB spec) | Octocode won turns on SPA/OOPIF, 4-style pagination & 7.5 MB spec; PW used `unsafe` JS | Octocode (Safety & Engine) |

</details>

[10 head-to-head challenges](benchmark/QUESTIONS.md#5-10-head-to-head-mcp-challenges) · [All 17 benchmark questions (`QUESTIONS.md`)](benchmark/QUESTIONS.md) · [Full ledger (`COMPARISON.md`)](benchmark/COMPARISON.md) · [Local test apps (`site.mjs`)](benchmark/site.mjs) · [Wire driver (`mcp-driver.mjs`)](benchmark/mcp-driver.mjs)

## Tools and capabilities

All **15 tools** are enabled by default on both MCP and CLI (zero presets):

| Family | Tools | What they do | Guide |
| --- | --- | --- | --- |
| **Browser & tabs** | `open`, `tabs`, `cleanup` | Launch or reuse Chrome, Firefox (BiDi), macOS Safari, or remote CDP; manage `Octocode🐙` or private contexts; stop and prune sessions. | [Tabs & policy](docs/tabs-and-policy.md) · [Firefox & Safari](docs/firefox.md) |
| **Plans, waits & flows** | `wait`, `run`, `flow` | Timer or DOM/URL/JS `wait`; 16-op `run` plans (`act` with `cache`/`preview`/OOPIF refs/Shadow `>>>`, `extract`, `snapshot` `SNAPSHOT_FIND`, `webmcp`, `observe.network`); 59 `flow`s + typed `flow save`. | [Browser plans](docs/browser-execution.md) · [Flows](docs/flows.md) |
| **DevTools & live CDP** | `check`, `cdp`, `protocol`, `schema` | 29 DevTools recipes (`dev-check`, ECMA-426 `source-map`, `coverage`, `storage-dump`, `trace-capture`); live 59-domain CDP reflection and invocation (`PWA.*` pipe host); offline contract & 20 guide topics. | [Checks](docs/cdp-checks.md) · [CDP protocol](docs/cdp-protocol.md) · [All 59 domains](docs/cdp-domains.md) |
| **Evidence & sessions** | `query`, `session`, `proxy`, `script`, `helper` | SHA-256-pinned `query` pagination (rows or byte windows); durable `session`s; loopback token `proxy`; consent-gated `script`; offline evidence `helper`s. | [Evidence & storage](docs/evidence-files.md) · [MCP & CLI](docs/mcp-cli.md) |

- **WebMCP & agent discovery:** Fresh `open` launches enable `--enable-features=WebMCP`, auto-reporting tools from CDP `WebMCP`, `document.modelContext`, and `form[toolname][tooldescription]`. Invoke them with `{ op: "webmcp", name, input }` (non-read-only calls require `acknowledge: true`). Server instructions also index `/.well-known/{agent-card,mcp,agents,ard}.json` and `/llms.txt`.
- **Sandboxed execution & storage:** Captures live under `<workspace>/.octocode/octocode-browser-tools/tmp/sessions/<sessionKey>/`, auto-pruned after 3 days or on `cleanup { pruneDays }`. See [evidence-files.md](docs/evidence-files.md#where-everything-is-stored--cleanup) for the full layout.

## How a session works

| Workload | Browser mode |
| --- | --- |
| **UI checks, `localhost`, CI, public pages** | **Headless isolated** (`open { url }` — default background Chrome, auto-cleaned on exit). |
| **Signed-in personal Chrome (Passkeys, SSO)** | **Default Chrome** (`open { url, defaultBrowser: true, acknowledge: true }`) — visible purple **`Octocode🐙`** group, hides personal tabs, preserves browser on `cleanup`. |
| **Visual run or domain cookie import** | **Visible isolated** (`open { url, headless: false }`; add `cookies: { domains: [...] }, acknowledge: true` for approved cookies). |
| **Cloud / remote browsers** | **Remote CDP bridge** (`open { url, remote, acknowledge: true }` — secret URL stays off argv/disk; `cleanup` stops only the local bridge). |
| **Cross-browser checks** | **Firefox BiDi or macOS Safari** (`open { url, browser: "firefox" }` or `{ url, browser: "safari", headless: false }`). |

To retain Chrome across multiple MCP connections, start the server with `--mcp --browser-lifetime=host` and call `cleanup` when the host finishes (default `--browser-lifetime=server` stops launched isolated browsers on server exit).

## Agent skill

```sh external=skill-install
npx -y @octocodeai/octocode-mcp skill install octocode-browser-tools --platform codex --project-dir .
```

Supports `codex`, `claude`, `cursor`, `copilot`, `gemini`, `opencode`, `pi`, or `all` (`--global` for user-wide install). Source: [skills/octocode-browser-tools/SKILL.md](skills/octocode-browser-tools/SKILL.md) · [Operating guide](docs/operating.md)

## Node.js API

```js
import {
  chrome,
  closeChrome,
} from '@octocodeai/octocode-browser-tools/runtime';

await chrome.open({ url: 'https://example.org' });
closeChrome();
```

## Develop

From the repository package directory (`packages/octocode-browser-tools`):

```sh
yarn verify
node tools/verify-browser.mjs --run
```

[Browser verification suite](docs/browser-verification.md) · [Architecture](ARCHITECTURE.md)
