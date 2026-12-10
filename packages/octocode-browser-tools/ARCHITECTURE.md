# Octocode Browser Tools architecture

`@octocodeai/octocode-browser-tools` exposes browser plans, standalone and DOM `wait`, 29 DevTools capture recipes, 59 parametrized flows, WebMCP discovery/invocation, Firefox WebDriver BiDi, macOS Safari WebDriver, and the live Chrome DevTools Protocol (over both `--remote-debugging-port` and `--remote-debugging-pipe`) through one unified 15-tool contract across stdio MCP (`dist/mcp.js`), `/cli` (`dist/cli.js`), and Node.js (`dist/runtime.js`). For usage, start with [README.md](README.md) and [docs/operating.md](docs/operating.md).

## Source ownership

| Layer | Source of truth | Responsibility |
| --- | --- | --- |
| Public contract | [`chromeContract.ts`](src/contract/chromeContract.ts), [`chromeCommands.ts`](src/contract/chromeCommands.ts), [`chromePlan.ts`](src/contract/chromePlan.ts), [`chromeOptions.ts`](src/contract/chromeOptions.ts), [`chromeDomains.ts`](src/contract/chromeDomains.ts) | Tool inputs, descriptions, MCP server instructions, 16 plan operations, 29 recipe options, 20 `schema` guide topics, and output budgets. |
| Dual schema & build | [`src/contract/chrome.ts`](src/contract/chrome.ts), [`tools/build.mjs`](tools/build.mjs), [`adapter.ts`](src/adapter.ts) | Serves trimmed `tools/list` JSON Schemas (`chromeAdvertisedSchemaFor` + `trimJsonSchema`, `< 5,300` est. tokens) while validating every call against full Zod schemas (`chromeSchemaFor`); emits Zod-free `dist/engine/chrome-contract.mjs` data constants for fast worker startup. Never edit `dist/`. |
| Public interfaces & scheduling | [`adapter.ts`](src/adapter.ts), [`functions.ts`](src/functions.ts), [`invocation.ts`](src/invocation.ts), [`command-policy.ts`](src/command-policy.ts) | MCP/`/cli`/`chrome.*` parity, `JSON.rawJSON` 64-bit number preservation on `/cli --json`, `stderr` console routing on `--mcp`, offline vs port-locked scheduling, warm-worker pooling, and failure shaping. |
| Engine dispatch & flows | [`cli.mts`](src/engine/cli.mts), [`cli-catalog.mts`](src/engine/cli-catalog.mts), [`flow-command.mts`](src/engine/flow-command.mts), [`flows/`](src/engine/flows/flow-core.mts) | Route typed and `/raw` commands to offline readers, browser lifecycle, `check` recipes, or expanded `run` plans. |
| Browser lifecycle, pipe host & multi-engine | [`open-browser.mts`](src/engine/open-browser.mts), [`chrome-pipe-host.mts`](src/engine/chrome-pipe-host.mts), [`default-browser-bridge.mts`](src/engine/default-browser-bridge.mts), [`firefox/`](src/engine/firefox/cli.mts), [`safari/`](src/engine/safari/cli.mts) | Isolated Chrome launch with `--remote-debugging-pipe` (`PWA.*` + persistent target routes/logpoints/screencasts), 3-tier `defaultBrowser` attach, purple `'Octocode🐙'` tab-strip isolation, Firefox WebDriver BiDi relay, and macOS `safaridriver` W3C WebDriver host. |
| Execution & sandboxes | [`browser-execute.mts`](src/engine/cdp-checks/browser-execute.mts), [`cdp-runner.mts`](src/engine/cdp-runner.mts), [`warm-runner.mts`](src/engine/warm-runner.mts), [`cdp-sandbox.mts`](src/engine/cdp-sandbox.mts), [`sandbox-staging.mts`](src/engine/sandbox-staging.mts) | Target resolution, pooled `node --permission` warm workers, 1-hop recipe/script sandboxes, step execution, and deterministic socket teardown. |
| Evidence & continuations | [`cdp-runner-session.mts`](src/engine/cdp-runner-session.mts), [`capture-result.mts`](src/engine/capture-result.mts), [`evidence-query.mts`](src/engine/evidence-query.mts), [`artifact-query.mts`](src/engine/artifact-query.mts) | Disk-first capture persistence, inline size budgets (`<= 6 KB` snapshots, `<= 16 KB` JSON), and SHA-256-pinned `query` continuations. |

All three public entry points expose the same 15 tools (`open`, `tabs`, `wait`, `run`, `flow`, `check`, `cdp`, `protocol`, `schema`, `query`, `session`, `proxy`, `script`, `helper`, `cleanup`). Internal engine routes (`targets`, `group`, `cookies`, `dev-check`, `snapshot`, `screenshot`, `artifact`, `skill`) stay behind `/raw`.

## Execution lanes and data flow

```mermaid
flowchart TD
  caller["MCP / /cli / chrome.*"] --> validate["invocation.ts: Zod parse + command-policy.ts"]
  validate -- "Pure timer wait {ms}" --> timer["In-process sleep (AbortSignal-aware)"]
  validate -- "canRunOffline (query, schema, helpers)" --> offline["Lock-free offline reader"]
  validate -- "Browser-bound (per-port queue + file lock)" --> router{"Warm-eligible?"}
  router -- "targets, run, cdp, snapshot, screenshot" --> warm["Pooled warm worker (node --permission, <=4)"]
  router -- "open, cleanup, check, flow, proxy, script, HAR" --> oneshot["1-hop child / sandbox"]
  warm --> ws["Fresh CDP WebSocket (closed in finally)"]
  oneshot --> ws
  ws --> chrome["Isolated Chrome or Default-Browser Bridge"]
  warm --> disk[".octocode/octocode-browser-tools/tmp/"]
  oneshot --> disk
  disk --> offline
  disk --> shape["capture-result.mts + failurePayload -> bounded reply + next.*"]
  offline --> shape
```

| Execution lane | Commands | Concurrency, lifetime & deadline rules |
| --- | --- | --- |
| **1. In-process & lock-free offline** | Pure timer `wait {ms}` and pure `{op: "wait", ms}` `run` plans; `query`, `schema`, `artifact`, `skill`, `snapshot-query`, `measure-query`, `har-pager` ([`command-policy.ts`](src/command-policy.ts)) | Never acquires a port lock; runs in parallel with active browser plans so agents filter saved snapshots, HARs, and CSVs over pure MCP (`~30–60 ms`, zero host filesystem tool dependency). |
| **2. Pooled warm worker** | `targets`, `run` (without `routeFromHar`), `cdp`, `snapshot`, `screenshot` ([`warm-runner.mts`](src/engine/warm-runner.mts)) | Serialized per `port` in-process (`portQueues`) and across processes ([`port-lock.mts`](src/engine/port-lock.mts): `~/.octocode/chrome-devtools/locks/port-<port>.lock`). Pool holds up to `4` `node --permission` workers (`cwd:port`), evicts after `30 s` unref'd idle or RSS growth, and opens/closes a fresh CDP WebSocket per job (`~7–21 ms` dispatch). |
| **3. Port-locked 1-hop child** | `open`, `cleanup`, `check`, `flow`, `proxy`, `session`, `script`, `run` with `routeFromHar` ([`cdp-sandbox.mts`](src/engine/cdp-sandbox.mts)) | Acquires the same per-port locks and passes `OCTO_PORT_LOCK_HELD` to children. `run` and `flow run` enforce per-step deadlines (`waitMs` / `timeoutMs`) rather than a fixed global cap; single-shot commands enforce `engineDeadline` (`max(300s, timeoutMs + 60s) + 10s`). |

### Reply and failure shaping

1. **Evidence before truncation**: [`invocation.ts`](src/invocation.ts) streams child `stdout`/`stderr` (`0o600` files under `.octocode/octocode-browser-tools/tmp/adapter/<uuid>/`), and step runners write `browser-steps.jsonl`, `cdp-<n>.json`, and `events-<id>.jsonl` before [`capture-result.mts`](src/engine/capture-result.mts) builds the compact reply (`text` and `structuredContent` match on MCP).
2. **Chained plan references**: Named [flows](src/engine/flows/flow-core.mts) expand `{{param}}` placeholders and `repeat` loops, then pass [`plan-validate.mts`](src/engine/cdp-checks/plan-validate.mts) before connecting. Inside `run`, `$step` reads raw CDP step results and `$event` reads matched listener payloads without wrapper envelopes.
3. **Actionable errors**: On non-zero exit, `failurePayload` strips sandbox startup banners, extracts coded `[FINDING]`/`[ERROR]` causes or failed step diagnostics (including ECMA-426 source-mapped `.ts:line` frames and `failedOptionalSteps`), and attaches the single highest-signal continuation (`next.stderr` or `next.capture`).

## Protocol, target, and interaction invariants

| Mechanism | Owner | Invariant |
| --- | --- | --- |
| Live protocol reflection | [`cdp-schema.mts`](src/engine/cdp-schema.mts) | Reflects `/json/protocol` and caches per endpoint + browser version; unknown newer Chrome fields warn without blocking execution. |
| Scope & auto-enable | [`cdp-scope.mts`](src/engine/cdp-scope.mts), [`plan-protocol-ops.mts`](src/engine/cdp-checks/plan-protocol-ops.mts) | Tracks `Domain.enable`/`disable` per socket, retries non-mutating wrong-scope errors (`-32601`/`-32000`) on the browser WebSocket in `auto` mode, never auto-enables `Fetch` or parameterized enables, and registers consecutive `listen` steps before enabling domains so buffered replay events are captured. |
| Frames, OOPIFs & prerender swaps | [`plan-scopes.mts`](src/engine/cdp-checks/plan-scopes.mts), [`target-events.mts`](src/engine/target-events.mts), [`navigation-events.mts`](src/engine/navigation-events.mts) | Binds same-origin frames with isolated worlds, routes OOPIF/worker flattened sessions over their owning socket, ignores Speculation Rules `subtype: "prerender"` shadow targets on attach, and rebinds the root session across prerender activations. |
| Verified trusted input | [`dom-locate.mts`](src/engine/cdp-checks/dom-locate.mts), [`dom-actionability.mts`](src/engine/dom-actionability.mts), [`dom-pointer.mts`](src/engine/cdp-checks/dom-pointer.mts), [`human-input.mts`](src/engine/human-input.mts) | Resolves `ref`, CSS `selector`, or AX `role`+`name` (`nth`/`exact` across frames), applies `Page.getLayoutMetrics` scroll offsets to hit-tests, dispatches `isTrusted` CDP input (`click`, `rightclick`, `holdMs`, `drag`, file-chooser `upload`), and never auto-repeats a timed-out mutation. |
| WebMCP, FedCM & source maps | [`webmcp-tools.mts`](src/engine/cdp-checks/webmcp-tools.mts), [`sourcemap-resolver.mts`](src/engine/sourcemap-resolver.mts), [`live-har-monitor.mts`](src/engine/cdp-checks/live-har-monitor.mts) | Surfaces `WebMCP` domain, `document.modelContext`, and declarative `<form toolname>` tools; records PII-redacted `FedCm.dialogShown` prompts; resolves minified stacks through regular and indexed ECMA-426 VLQ source maps. |

## Security and trust boundaries

| Boundary | Owner | Enforcement |
| --- | --- | --- |
| **Runner filesystem & network sandbox** | [`cdp-sandbox.mts`](src/engine/cdp-sandbox.mts), [`cdp-runner-guard.mts`](src/engine/cdp-runner-guard.mts) | `node --permission` restricts runner writes to `.octocode/octocode-browser-tools/` (`tmp/`, `sessions/`, `action-cache.json`) and blocks outbound non-loopback sockets inside worker processes (defense against accidental writes/egress, not a hostile-code VM). |
| **CDP consent & URL policy** | [`cdp-policy.mts`](src/engine/cdp-policy.mts) | Single gate requiring `acknowledge: true` for destructive, cookie-reading, or request-spoofing methods; inspects nested `Target.sendMessageToTarget` payloads; rewrites deprecated `redirect` twins; enforces restricted URL schemes and `allowOrigins`. |
| **Default-browser bridge & CSRF/origin guards** | [`default-browser-bridge.mts`](src/engine/default-browser-bridge.mts), [`visual-tab-group.mts`](src/engine/visual-tab-group.mts), [`extension/`](extension/service-worker.js) | Attaches through Chrome 144+ `DevToolsActivePort` → bundled MV3 `extension/` (`/octocode-extension` WebSocket restricted to `chrome-extension://` origins) → macOS JXA (`Page.navigate` + `Runtime.evaluate`, failing fast with a `chrome://inspect/#remote-debugging` diagnostic on unsupported domains). `/json/*` HTTP endpoints enforce loopback `Host` + `Origin`/`Sec-Fetch-Site` CSRF checks; `octoTabIds` hides personal tabs outside `'Octocode🐙'` and blocks `Browser.close`. |
| **Secret & untrusted-content hygiene** | [`live-har-monitor.mts`](src/engine/cdp-checks/live-har-monitor.mts), [`plan-redact.mts`](src/engine/cdp-checks/plan-redact.mts), [`invocation.ts`](src/invocation.ts) | Redacts URL query secrets and auth headers in `observe.network` captures; streams `flow` `params` and `cdp` `params` over `stdin` (`-`) rather than OS `argv`; marks non-`readOnlyHint` WebMCP outputs `untrustedContent: true`. |
| **Deterministic browser teardown** | [`invocation.ts`](src/invocation.ts), [`open-browser.mts`](src/engine/open-browser.mts) | `ownedIsolatedBrowsers` tracks `{cwd, port}` for browsers launched by this process (`reused: false`) and terminates warm workers, active children, and owned isolated Chrome instances on `cleanup`, `closeChrome()`, `SIGINT`/`SIGTERM`, or MCP `stdin` EOF. With `--browser-lifetime=host`, shutdown still stops engines and workers; the host owns Chrome cleanup across connections. |

## Evidence and session stores

| Store / reader | Scope and integrity |
| --- | --- |
| `query` row mode ([`evidence-query.mts`](src/engine/evidence-query.mts)) | Streams JSON arrays, selected objects/scalars, or JSONL; applies `where` predicates before paging and `select` projections on output; pins continuations to source SHA-256 and emits window continuations for oversized rows. |
| `query` window mode ([`artifact-query.mts`](src/engine/artifact-query.mts)) | Streams byte windows (`text`/`binary`) or UTF-16 windows over a normalized JSON-pointer value index ([`json-pointer-index.mts`](src/engine/json-pointer-index.mts)) without buffering entire multi-megabyte captures in memory. |
| Multi-step captures | First `snapshot`/`screenshot`/`pdf` writes to the run root (`page-screenshot` tiles pages taller than `8,000 px`); subsequent captures write under `step-<n>/` while advancing live `eN` refs. |
| Durable `session` store ([`session-store.mts`](src/engine/session-store.mts)) | Optional `.octocode/octocode-browser-tools/sessions/<id>` workspace with incarnation counters, writer leases, and atomic capture publishing — separate from per-port ephemeral metadata (`cdp-session-meta-<port>.json`). |

## Extension decision map

| Need | Where to implement | Required verification |
| --- | --- | --- |
| Multi-step workflow over existing ops | `run` plan, or a built-in template in [`src/engine/flows/`](src/engine/flows/flow-core.mts) | Template + expanded-plan validation, listener-before-trigger ordering, postconditions. |
| Unwrapped CDP command or event | Existing `protocol` + `cdp` / `listen` / `waitEvent` / `readStream` | Correct `scope`, live parameter shape, `acknowledge` gate in [`cdp-policy.mts`](src/engine/cdp-policy.mts), saved output. |
| Multi-file capture or stream window | Recipe in [`src/engine/cdp-checks/`](src/engine/cdp-checks/) + [`chromeOptions.ts`](src/contract/chromeOptions.ts) | Index + artifact writing, `finally` socket/domain teardown, `query` continuation reachability. |
| Plan operation | [`chromePlan.ts`](src/contract/chromePlan.ts), [`plan-validate.mts`](src/engine/cdp-checks/plan-validate.mts), and `plan-*-ops.mts` | `$step`/`$event` resolution, step deadlines, `browser-steps.jsonl` entries, frame/session scoping. |
| Top-level tool | [`src/contract/`](src/contract/chrome.ts), [`command-policy.ts`](src/command-policy.ts), [`adapter.ts`](src/adapter.ts), [`invocation.ts`](src/invocation.ts), [`cli.mts`](src/engine/cli.mts), docs | MCP/`/cli`/`chrome.*` parity, `< 5,300`-token `tools/list` gate (`tools/measure-surface.mjs`), sandbox staging, [`tools/doc-examples.mjs`](tools/doc-examples.mjs). |

## Verification gates

- **Build, zero-`any` & contract checks**: `yarn build`, [`tools/check.mjs`](tools/check.mjs) (guidance-only skill boundary + strict zero-`any` across `.ts`/`.mts`/`.d.ts`), `yarn typecheck`, and [`tools/doc-examples.mjs`](tools/doc-examples.mjs) (validates Markdown CLI/JSON examples against live command schemas).
- **Unit suite (`tests/unit/`)**: `yarn test` covers protocol routing, policy/CSRF/origin gates, frame/prerender scopes, SHA-256 pagination continuations, and surface token budgets.
- **Live Chrome suite ([`docs/browser-verification.md`](docs/browser-verification.md))**: `node tools/verify-browser.mjs --run` exercises real Chrome navigation, frames/OOPIFs, tab groups, cookies, workers, downloads, network interception, and source maps; `benchmark/site.mjs` + `benchmark/mcp-driver.mjs` run wire-metered agent evaluations ([`benchmark/COMPARISON.md`](benchmark/COMPARISON.md)).
