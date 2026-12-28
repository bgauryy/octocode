# Combined browser flows and focused evidence

Batch known dependent actions, waits, frames, and protocol calls in one `run` plan. When the next step depends on unseen UI (a menu, modal, or search result), end the plan with `snapshot` or `extract` and decide from that observation.

```sh external=input-file
octocode-browser-tools /cli run --input /absolute/run-input.json --json
```

Validate an inner plan offline without Chrome through `octocode-browser-tools /raw run --plan /absolute/plan.json --dry-run`. Unknown fields, invalid actions, and unacknowledged sensitive steps fail before connecting. Required failures stop the plan immediately; failed mutations are never auto-retried.

```json chrome=run
{
  "connection": { "port": 9222, "target": "<observed-target-id>" },
  "plan": {
    "waitMs": 8000,
    "observe": { "network": true, "afterMs": 0 },
    "steps": [
      { "op": "goto", "url": "https://example.com", "after": { "selector": "input[type=search]" } },
      { "op": "act", "role": "textbox", "name": "Search", "action": "fill", "value": "browser" },
      { "op": "act", "role": "button", "name": "Search", "action": "click", "after": { "text": "Results" } },
      { "op": "extract", "selector": "main a", "fields": ["text", "href"] }
    ]
  }
}
```

## Plan operations (16)

| Operation | Fields and behavior |
| --- | --- |
| `goto` | Navigates root page to `url`, waits for commit + `document.readyState` (`interactive`\|`complete`), then `after`. |
| `history` | `direction`: `"back"` or `"forward"` one root history entry; fails if none exists. Refresh stale `ref`s after full-document moves. |
| `reload` | Reloads root page (`ignoreCache: true` bypasses HTTP cache) + optional `after`. |
| `act` | `action`: `click`, `dblclick`, `rightclick`, `hover`, `fill`, `type`, `press`, `select`, `check`, `uncheck`, `focus`, `scroll`, `upload`, `drag`, `inspect`, `wait`. Target: `ref` (including cross-origin `<iframe>` OOPIF refs from `snapshot`), CSS `selector` (`host >>> inner` pierces open Shadow DOM), or `role` + `name` (matches text, `aria-label`, `aria-labelledby`; `exact`, 0-based `nth`; omit target for page-level `press` like `Escape`). A `name` without `role` on `fill`, `type`, `select`, `check` or `uncheck` keeps the elements that action can operate on (a field over a same-named heading or link, date/time/color inputs included); a `role` + `name` miss whose name another role holds fails at once and names that role. `fill` on date, time, month, week, color and range inputs sets the value directly. Optional `value`, `key`, `holdMs`, `toRef`, `toSelector`, `dialog` (`"accept"`, `"dismiss"`, or `{accept, promptText?}`), `preview: true` (returns `done: "previewed"` + `step.preview` with form secrets masked as `[REDACTED]`, without dispatching or caching), `cache`, `after`. A click that opens a popup sets `step.popup = {url, targetId}`, and a missed target/wait on a login/OTP/CAPTCHA page sets `authHandoffRequired` (`AUTH_HANDOFF_REQUIRED`). `cache: "label"` (letters, digits, `.`, `_`, `-`; up to 64) remembers the element a successful act used under page origin + label in `<workspace>/.octocode/octocode-browser-tools/action-cache.json` (selector including open Shadow `>>>` chains, role, accessible name, tag; never `value` or typed text; 0600, bounded, least recently used evicted). When the step's own target matches nothing, the remembered selector and then the remembered role + name are tried inside the same step deadline; a candidate counts only if it matches exactly one element, and a remembered selector also only if that element has the remembered tag and role (its name may differ). An unreadable store is ignored with a `[WARN]`. A recovery is reported as `healed: {cache, via: "selector"\|"role+name"}` and the entry is rewritten. A step with `cache` and no target uses the entry directly; with no entry it fails at once naming the label and origin. |
| `wait` | Standalone `wait` tool or `{op: "wait"}` step: `ms` (pure `{ms}` on top-level `wait` or pure `{op: "wait", ms}` `run` plans needs no browser), visible target (`ref` including OOPIF refs, `selector`, `role`+`name`), `text`, `value`, `url`, `expression` (awaits Promises until truthy), `loadState` (`"load"`\|`"networkIdle"` + `idleMs`), or `after` (`schema {command: "wait"}` lists all 15 fields). |
| `extract` | CSS `selector`; `fields`: `text`, `href`, `value`, `role`, `name`, `title`, `src`, `html`, or any HTML attribute (`data-sku`, `aria-expanded`); default `["text","href"]`. `allowEmpty: false` fails on 0 matches. |
| `webmcp` | Lists (omit `name`) or invokes (`name` + `input`, `$step`/`$event` refs supported) W3C WebMCP tools (`WebMCP` domain, `document.modelContext`, or `form[toolname][tooldescription]`). Non-`readOnlyHint` tools require `acknowledge: true`. Consent, navigation and declarative forms: [web-research](web-research.md#webmcp-page-tools). |
| `evaluate` | Runs `expression` in target realm; awaits Promises by default (`awaitPromise: false` disables). |
| `cdp` | Calls any installed `Domain.method` (`params`, `scope: "auto"\|"page"\|"browser"`, `enable`, `acknowledge`, `save`); writes `cdp-<n>.json`. |
| `protocol` | Saves live schema definitions and types for `domain` and optional `member`. |
| `listen` | Unique `id`, `event` (`Domain.event`), optional `where` pointer predicates; streams events to `events-<id>.jsonl`. Consecutive `listen` steps install before domain enablement so initial replay is captured. |
| `waitEvent` | Waits for earlier `listener` `id` to reach `count` (default `1`) within the step deadline. |
| `readStream` | Drains `IO.read` chunks (`handle` string or `$step`/`$event` ref, `size` default `65536`) to JSONL through EOF and closes unless `close: false`. |
| `snapshot` | Runs `page-snapshot` (`options`: `SNAPSHOT_OUTLINE`, `SNAPSHOT_ROOT`, `SNAPSHOT_MAX`, `SNAPSHOT_FIND` filters by role, name or text and keeps the same refs, ...); updates live `eN` refs. `snapshot`, `screenshot` and `pdf` save to `files` on their own: only `extract`, `evaluate`, `webmcp` and `cdp` take `save`. |
| `screenshot` | Runs `page-screenshot` (`options`: `SHOT_FULL`, `SHOT_SELECTOR`, `SHOT_SCALE`, `SHOT_ANNOTATE`, ...). |
| `pdf` | Runs `page-pdf` (`options`: `PDF_LANDSCAPE`, `PDF_PRINT_BACKGROUND`, `PDF_SCALE`). |

## Execution controls, optional steps, and references

- **Multi-capture isolation**: First `snapshot`/`screenshot`/`pdf` writes to the run root; later steps write under `step-<n>/` without overwriting earlier captures.
- **Optional & loop-break steps**: `optional: true` records a step failure in `failedOptionalSteps` and continues; `optional: "break"` records it and stops remaining steps cleanly (used by `paginate-list` when `Next` disables).
- **Deadlines**: Step `timeoutMs` overrides plan `waitMs` (default `8000` ms); per-request `commandMs` defaults to `waitMs` (capped by runner `--timeout`, default `60000` ms). A DOM wait (`wait` with a target or text, `act` and its `after.text`) stops up to `1000` ms (a third of a short `timeoutMs`) before the step deadline, so its failure is reported in time, or earlier when the page shows why the target cannot appear (closed `<dialog>`, virtualized grid); `WAIT_TIMEOUT … appeared within <n>ms` states the time it actually waited. There is no arbitrary whole-plan wall-clock cap.
- **Postconditions (`after`)**: `{text?, selector?, url?}` verifies literal text, a visible non-transparent selector, an exact URL (or same-origin path/query/hash), or their combination. Prefer content `after` conditions over fixed sleeps (`settleMs` defaults to `0`).
- **Plan-wide observation & HAR replay**:
  - `observe.network: true` (+ `afterMs`, such as `1500` to catch requests that start after the last step) records HAR metadata and redacted `4xx`/`5xx` text/JSON bodies across the root page and related child frames/workers ([target coverage](storage-and-network.md#request-inventory-then-detail)).
  - `observe.downloads: true` stages files into `downloads/` (SHA-256 verified) with `downloads-index.json` and top-level `downloadedFiles` ([download recipe](evidence-files.md#page-console-and-download-recipes)).
  - `routeFromHar: {file, urlPattern?, notFound?: "abort"|"continue", acknowledge: true}` replays HAR 1.2 traffic offline or in hybrid mode (`har-replay.json`).
  - On required-step failure, `flow.failure.diagnostics` attaches ECMA-426 source-mapped exceptions, console errors, and failed/`4xx`/`5xx` requests; exceptions and console errors stamped before the run began (Chrome replays them on a reused tab) are listed apart under `beforeWindow`; `browser-steps.jsonl` records `running` vs terminal step states.
- **Chained `$step` & `$event` pointers**: Pass `{"$step": 2, "pointer": "/root/nodeId"}` or `{"$event": "trace", "pointer": "/stream"}` into `cdp.params`, `webmcp.input`, `session`, or `readStream.handle`. Pointers address Chrome's raw reply directly (`/root/nodeId` for `DOM.getDocument`, `/result/objectId` for `Runtime.evaluate`).

## User input and event coverage

| Interaction | Route | Boundary and verification |
| --- | --- | --- |
| Click, double/right click, pointer over, checkbox | `act` `click`, `dblclick`, `rightclick`, `hover`, `check`, `uncheck` (`holdMs` optional) | Trusted pointer input aimed with `DOM.getContentQuads`; verify resulting DOM/URL state. |
| Text, keys, shortcuts, IME | `act` `fill`, `type`, `press` (`Control+a`, `Shift+F10`, `Escape`); `flow` `ime-input` | `fill` replaces value; `type` dispatches keystrokes; `ime-input` runs native composition ([input flows](flows.md#native-input-flows)). |
| `<select>` single or multi | `act` `select` (value/label); `flow` `select-options` (CSS `optionSelector`) | Dispatches `input`/`change` and verifies selected option identities. |
| Focus & file upload | `act` `focus`, `upload` (`<input type="file">` or custom file-chooser button) | Uses `DOM.setFileInputFiles` or `Page.setInterceptFileChooserDialog` without opening the OS picker. |
| Scroll, drag, file drop | `act` `scroll`, `drag` (`toRef`/`toSelector`); `flow` `drop-file` | Trusted wheel, pointer/HTML5 drag, or native local-file drop. |
| JS dialogs (`alert`/`confirm`/`prompt`) | Plan or per-step `act` `dialog` (`"accept"`, `"dismiss"`, `{accept, promptText?}`) or `flow` `handle-dialog` | Per-step `dialog` overrides plan `dialog` and reports `step.dialog`; permission prompts use `flow` `grant-permission`. |
| Viewport coordinates, wheel, touch, pinch | `flow` `pointer-click`, `wheel`, `touch-tap`, `touch-scroll`, `touch-pinch` | Main-frame CSS coordinates without `act` hit testing; verify outcome afterward. |

`traceEvents: true` records trusted DOM event metadata and timing without logging typed characters or secrets. On timeout or interruption, follow [bounded retry](recovery.md#bounded-retry).

## Frame, session, prerender, and FedCM scope

- **`frame` vs `session`**: `frame: {selector}` scopes DOM steps to a same-process iframe's isolated world (`listen` requires `{id}`/`{url}` OOPIF target or `session`). `session` scopes `cdp`, `listen`, `readStream`, and DOM steps to a flattened `Target.attachToTarget` `sessionId` (mutually exclusive with `frame`; detach caller-owned sessions when done).
- **Prerender & FedCM**: Target selection skips hidden Speculation Rules `subtype: "prerender"` targets and automatically rebinds the root page socket if a navigation activates a prerendered page mid-`run`. Passive `FedCm.dialogShown` monitoring redacts account PII and reports an explicit user-handoff message when a native federated chooser blocks a step.

## Query saved results before paging

Replies return inline `data` / `snapshot`, workspace-relative `files`, the `evidence` manifest, and `{tool, query}` continuations (`next.steps`, `next.artifacts`, `next.findings`). Search hidden capture folders with Octocode `localSearch` or filter structured JSON/JSONL/HAR files with `query`:

```sh
npx -y @octocodeai/octocode-mcp localSearch '{"queries":[{"rgCommand":"rg -F --hidden --no-ignore <task-anchor> <capture-directory>"}]}'
npx -y @octocodeai/octocode-mcp localFetch '{"queries":[{"path":"<observed-result-file>","ranges":[{"startLine":1,"endLine":40}]}]}'
```

```bash
octocode-browser-tools /cli query --file /absolute/live-network.har --pointer /log/entries --where '[{"path":"/response/status","op":"gte","value":400}]' --limit 20
octocode-browser-tools /cli query --file /absolute/events.jsonl --format jsonl --where '[{"path":"/type","op":"eq","value":"input"}]'
```

`where` predicates AND `eq`, `ne`, `contains`, `gte`, `lte`, and `exists` before paging; `select` projects fields while preserving `sourceIndex`/`sourcePointer` ([evidence details](evidence-files.md)). Next: custom logic → [script-patterns.md](script-patterns.md); failed steps → [recovery.md](recovery.md).
