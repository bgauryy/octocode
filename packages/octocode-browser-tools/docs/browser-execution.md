# Combined browser flows and focused evidence

Use a plan for dependent actions whose targets and expected outcomes are already known. When the next action depends on an unseen menu, dialog or result, end the current plan with the needed read, then decide from that evidence. A new task does not require a new flow or a custom script.

```sh external=input-file
octocode-browser-tools /cli run --input /absolute/run-input.json --json
```

The typed CLI and MCP accept the same input object below: `connection` identifies the observed browser target, and `plan` carries the work. `--input -` reads that object from stdin; `--json` selects JSON output. Prefer a file or stdin for large inputs. Execution stages a private plan file and saves the complete plan with its results.

For a **plan-only** file, the raw engine route is `octocode-browser-tools /raw run --plan /absolute/plan.json --dry-run`; it validates without contacting Chrome. Raw `--json` supplies plan JSON, whereas typed CLI `--json` controls output. Unknown fields, invalid actions and unsupported operations fail before any step. Each step resolves its current target, saves results and stops on failure unless marked `optional`. The executor never repeats a failed mutation automatically.

```json chrome=run
{
  "connection": {
    "port": 9222,
    "target": "<observed-target-id>"
  },
  "plan": {
    "waitMs": 8000,
    "observe": {
      "network": true,
      "afterMs": 0
    },
    "steps": [
      {
        "op": "goto",
        "url": "https://example.com",
        "after": {
          "selector": "input[type=search]"
        }
      },
      {
        "op": "act",
        "role": "textbox",
        "name": "Search",
        "action": "fill",
        "value": "browser"
      },
      {
        "op": "act",
        "role": "button",
        "name": "Search",
        "action": "click",
        "after": {
          "text": "Results"
        }
      },
      {
        "op": "extract",
        "selector": "main a",
        "fields": ["text", "href"]
      }
    ]
  }
}
```

Use the page's observed labels and selectors; this example is a plan shape, not a site contract.

| Operation    | Fields and behavior                                                                                                                                                                                                                                                                                                                                                                                                                                           |
| ------------ | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `goto`       | Root `url`; waits for navigation commit and document readiness, including redirects. `after` adds task readiness.                                                                                                                                                                                                                                                                                                                                             |
| `history`    | `direction` `back` or `forward`: moves one session-history entry of the root page and waits for the commit (or same-document navigation) and document readiness; fails without navigating when no such entry exists. `after` adds task readiness. Element refs from before a full-document move recover by role and name or fail as stale.                                                                                                                    |
| `reload`     | Reloads the root page (`ignoreCache: true` bypasses the HTTP cache) and waits like `goto`. `after` adds task readiness.                                                                                                                                                                                                                                                                                                                                       |
| `act`        | `action` and explicit `ref`, `selector`, or `role` + `name` (`exact: false` or automatic unique substring fallback, plus optional 0-based `nth` when multiple controls match); trusted input and actionability checks; foregrounds the owning page, including isolated frames. Optional `value`, `key`, `toRef`, `toSelector`.                                                                                                                                |
| `wait`       | A visible element target (`ref`, `selector`, or `role` + `name` with optional `nth` / `exact`), a text `value`, or an `after` condition `{text?, selector?, url?}` alone; no action. At least one condition is required.                                                                                                                                                                                                                                      |
| `extract`    | CSS `selector`; all matches saved. `fields`: `text`, `href`, `value`, `role`, `name`; default text + href. `name` reads aria-label/name attributes, not computed accessible name. Zero matches return an empty result with a `note` and the plan continues; `allowEmpty: false` makes zero matches fail the plan.                                                                                                                                             |
| `cdp`        | Any installed `Domain.method`, optional object `params`; saves the full result. Runtime exceptions fail.                                                                                                                                                                                                                                                                                                                                                      |
| `evaluate`   | Application-specific `expression`, optional `awaitPromise`; exceptions fail and results are saved. Use when the needed state or operation has no native equivalent.                                                                                                                                                                                                                                                                                           |
| `readStream` | String or referenced `handle`, optional `size` (1–1048576, default 65536); saves every IO.read chunk through EOF as JSONL, then closes unless `close: false`.                                                                                                                                                                                                                                                                                                 |
| `listen`     | Unique `id`, `event` as Domain.event, optional `where` mapping JSON pointers in the payload to scalar equality tests; streams every event into JSONL, counts matches separately.                                                                                                                                                                                                                                                                              |
| `waitEvent`  | Earlier `listener` id, optional positive `count` (default 1); waits within the step readiness deadline.                                                                                                                                                                                                                                                                                                                                                       |
| `protocol`   | Installed `domain`, optional command/event `member`; selected definitions and domain types saved.                                                                                                                                                                                                                                                                                                                                                             |
| `snapshot`   | The `snapshot` recipe on the plan's page (or `session`): refs for controls, saved to `page-snapshot.json`, which later `ref` targets of the same target use. Optional `options`: exactly the standalone `snapshot` options (`SNAPSHOT_DEPTH`, `SNAPSHOT_MAX`, `SNAPSHOT_PAGE`, `SNAPSHOT_ROOT`, `SNAPSHOT_OUTLINE`, `SNAPSHOT_STDOUT`, `SNAPSHOT_WAIT_*`, ...), validated before the browser is touched; an unmet wait fails the step. No `after` or `frame`. |
| `screenshot` | The `screenshot` recipe on the plan's page (or `session`), saved as an image with its manifest. Optional `options`: exactly the standalone `screenshot` options (`SHOT_FULL` tiles, `SHOT_SELECTOR` element, `SHOT_SCALE`, `SHOT_FORMAT`, `SHOT_QUALITY`, `SHOT_ANNOTATE`); a missing element fails the step. No `after` or `frame`.                                                                                                                          |
| `pdf`        | The `page-pdf` recipe (`Page.printToPDF`) on the plan's page (or `session`), streamed to `page.pdf` (or `step-<n>/page.pdf` on repeated captures). Optional `options`: `PDF_LANDSCAPE`, `PDF_PRINT_BACKGROUND`, `PDF_SCALE` (`0.1` to `2`). No `after` or `frame`.                                                                                                                                                                                            |
| `webmcp`     | Lists or invokes W3C WebMCP page tools (`WebMCP` CDP domain, `document.modelContext`, or declarative `form[toolname][tooldescription]`). Omit `name` to save the tool list + `inputSchema`; pass `name` and optional `input` (`$step`/`$event` pointers supported), `frameId`, `waitMs`, `save`, and `acknowledge: true` (required for non-`readOnlyHint`, `consequentialHint`, or manual-submit declarative forms).                                           |

A plan can include multiple `snapshot`, `screenshot`, and `pdf` steps: the first writes in the run folder (`page-snapshot.json`, `screenshot-manifest.json`, `page.pdf`), and subsequent captures write under `step-<n>/` so earlier captures are never overwritten while `act` refs advance to the latest snapshot. The reply's inline `snapshot` reflects the final snapshot step. `plan.observe.downloads: true` stages browser downloads triggered during steps into `downloads/` (mode 0600, SHA-256 verified) and lists them in `downloads-index.json`. `plan.routeFromHar: { file, urlPattern?, notFound?: "abort" | "continue", acknowledge: true }` replays recorded HAR 1.2 responses offline (`notFound: "abort"`, default) or in hybrid mode (`notFound: "continue"`) and writes `har-replay.json`. When a required step fails on a page target, `flow.failure.diagnostics` automatically attaches recent uncaught exceptions (resolved through ECMA-426 source maps when present), console errors, and failed or `4xx`/`5xx` HTTP requests (origin + path only).

Every step accepts `optional: true` or `optional: "break"` (`false` is the required default; anything else fails validation before connecting). When an optional step fails, its row stays `failed` with its `optional` value and error, and its `after` is not evaluated; `optional: true` continues to the next step, whereas `optional: "break"` cleanly stops remaining steps (for example, ending a multi-page `paginate-list` loop when the `Next` button disables on the final page). The result lists each one in `failedOptionalSteps` (the flow page repeats it, and a later required failure's summary names them) and counts only finished steps in `completedSteps`. A plan whose only failures are optional is `ok`. A required failure still stops the plan, and an optional step that times out can still have changed the page: inspect before relying on it.

All steps accept `timeoutMs`, overriding `waitMs` (default 8000) for the whole step, including readiness, target polling and protocol requests. Individual protocol requests use plan `commandMs` (default `waitMs` or 8000), capped by the runner's `--timeout` (default 60000); each request is also capped by the remaining step deadline. Progress continues during a slow request. Pointer input uses direct trusted events; `fill` inserts the full value, while `type` sends key events without artificial typing delays. `after` accepts nonempty `text`, `selector`, or exact `url` (or their combination, including a same-origin relative path, query or hash). Actions verify requested text in their target realm; selectors must be visible. Document readiness alone does not prove SPA content is ready. `settleMs` defaults to zero; choose content conditions instead of fixed sleeps. `traceEvents: true` records input-event trust and timing without keys/data.

## Choose the state that proves the task

| Observed state           | What it proves                                                                                                    | Next check                                                                                                                         |
| ------------------------ | ----------------------------------------------------------------------------------------------------------------- | ---------------------------------------------------------------------------------------------------------------------------------- |
| Navigation committed     | The intended document replaced the old one; a same-document URL change needs no new document load.                | Confirm the resulting URL and application content.                                                                                 |
| Document ready           | `goto`, `history` and `reload` accept `document.readyState` of `interactive` or `complete`. Parsing has finished. | Images, requests and asynchronous rendering can still be pending. Use task-specific `after`.                                       |
| Application ready        | An `after` condition matched: literal text, a visible selector, an exact URL, or their conjunction.               | Read the resulting value, rows or control state. A pre-existing heading alone does not prove a new result arrived.                 |
| Input command accepted   | Chrome accepted the click/key command for the selected target.                                                    | Verify the visible effect or recorded event; acknowledgement alone does not prove delivery, a save, login or submission succeeded. |
| Timed out or interrupted | A deadline or cancellation ended observation.                                                                     | Inspect the live page and saved step journal before retrying; the mutation can already have applied.                               |

For a loading view, wait for an observed result marker rather than a fixed sleep or general network silence. Persistent connections and background polling can outlive a usable page. When the task specifically requires the browser `load` lifecycle, subscribe before the triggering action with `listen` and `waitEvent`; verify the relevant frame/document and then the application result. A menu or new window can change the target without navigating the original tab: list targets or take a fresh snapshot before selecting the next control. Downloads have their own completion states; use `plan.observe.downloads: true` or [the download recipe](evidence-files.md#page-console-and-download-recipes).

## User input and event coverage

Choose a supported `act` operation for observed DOM controls. Other event families use the installed CDP schema; a browser protocol method's presence is not a guarantee that the current platform, target or page supports it.

| User interaction                                  | Route                                                                                                              | Verification and boundary                                                                                                                                                                                                                                                                                       |
| ------------------------------------------------- | ------------------------------------------------------------------------------------------------------------------ | --------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Click, double/right click, pointer over, checkbox | `act` `click`, `dblclick`, `rightclick`, `hover`, `check`, `uncheck`                                               | Native pointer input with actionability checks (`rightclick` dispatches trusted right press/release and `contextmenu`); verify the resulting control/page state.                                                                                                                                                |
| Text, keys, keyboard shortcuts                    | `fill`, `type`, `press` (`key` such as `Control+a`, `Shift+F10`, `ContextMenu`, `F1`–`F12`); `flow` `ime-input`    | Native key/input events; `fill` replaces the value. Focus must be verified before global key input. IME flow composes and commits text after focusing the observed editable target.                                                                                                                             |
| Select option(s)                                  | `select` with one value or label; `flow` `select-options` with a CSS `optionSelector`                              | DOM selection plus synthetic `input`/`change`; not a native select-menu gesture. The flow verifies the exact selected option identities after handlers run. Its DOM fragment supports the selected document, an explicit frame or target session; shadow-root selectors need another route.                     |
| Focus, file upload                                | `focus`, `upload` with `<input type="file">` or custom file-chooser button and local paths                         | Focus uses `DOM.focus` with active-element readback; upload uses `DOM.setFileInputFiles` directly on file inputs (including hidden ones) or clicks a visible trigger button under `Page.setInterceptFileChooserDialog` (`Page.fileChooserOpened`), never opening the OS picker. Verify focus or selected files. |
| Scroll, drag/drop                                 | `scroll`, `drag` with an observed destination; `flow` `drop-file` for one local file                               | Native input; drag supports pointer and HTML5 paths. Verify position/drop result. File drop requires a current viewport point and a file on Chrome's machine; it does not automate the OS.                                                                                                                      |
| JavaScript alert, confirm, prompt, beforeunload   | Plan `dialog` for accept/dismiss; `flow` `handle-dialog` for `accept`, `promptText`, optional `trigger` and `ms`   | Subscribe before the trigger; verify dialog closure and page result. Browser permission prompts are separate.                                                                                                                                                                                                   |
| Right/middle click, modifiers, wheel, touch/pinch | `flow` `pointer-click`, `wheel`, `touch-tap`, `touch-scroll`, `touch-pinch`; explicit `Input.*` for other gestures | Use observed main-frame viewport CSS coordinates. These coordinate flows bypass `act` hit testing; pass a specific `successText` or verify state afterward.                                                                                                                                                     |
| Clipboard, file chooser, permission, new window   | Relevant `Browser`, `Page`, `Input`, `Target` or Runtime API after protocol discovery                              | Clipboard/permission changes require authorization; file chooser interception supplies an observed input, not OS automation. Confirm child-window ownership and select its target explicitly.                                                                                                                   |

`traceEvents:true` records scoped DOM event metadata for supported input, pointer, focus, drag, wheel/scroll, touch, composition, clipboard-event, form and validation families. It does not record keys, text, clipboard contents or file payloads, and is not a recorder of every DOM or operating-system event. Observe browser events with `listen`; inspect application state for effects that emit no useful event.

Use `flow show` to inspect an [input flow's parameters and complete expanded plan](flows.md#native-input-flows). Their `acknowledge:true` records that the requested input is authorized; it does not establish an application outcome. Prefer DOM/Accessibility/Input/Target commands for browser operations. Use application-specific evaluation only when the needed state has no native protocol equivalent.

## Frame and observation scope

Optional `frame` scopes a step. Use `{"selector":"iframe[title='Payment']"}` for a single same-process frame owner, or `{"id":"<FRAME_TARGET>"}` / `{"url":"/payment"}` for an isolated OOPIF or same-process child frame. URL matches are restricted to descendants of the selected tab and ambiguity fails. Inline frames use an isolated DOM world; page-script globals are unavailable there. Each inline step resolves its current frame/context. Navigate the root first, then scope child operations. Raw CDP commands still follow their domain's own scoping rules. `listen` with `frame.selector` is rejected during plan validation: same-process events cannot be isolated to that frame. Use an isolated frame id/URL or an explicit flattened session for scoped listeners.

`observe.network` attaches listeners before steps. `afterMs` is additional observation time after the flow, default zero. Completed, failed, redirected and pending requests remain in network artifacts. This observer captures metadata, not response bodies; use the body recipe or raw CDP for those. Related iframe and worker capture follows [Chrome's target relationship](storage-and-network.md#request-inventory-then-detail), with session provenance and per-target domain/errors in `targetEvents`. Traffic preceding attachment remains unobserved; new children pause during capture setup, which can affect timing. All executor results are saved through digest-pinned artifact continuations.

## Adaptive navigation and advanced plans

| Missing information                                | Use the existing mechanism                                                                                           |
| -------------------------------------------------- | -------------------------------------------------------------------------------------------------------------------- |
| The next control or destination is unknown         | Read a snapshot or targeted extraction, then choose the next transition.                                             |
| A later native command needs a prior result        | Bind `$step` and a JSON pointer; do not copy handles into page globals.                                              |
| A completion is reported as an event               | Install `listen` before the trigger, then `waitEvent` and `$event`.                                                  |
| A long response is a protocol stream               | Use `readStream` and read the saved bytes through continuations.                                                     |
| A known transition is reused with different values | Inspect and adapt a flow's complete `plan`; retain its observation settings.                                         |
| A task needs several images or native captures     | Use repeated `snapshot`, `screenshot` or CDP capture steps; unique `save` names keep custom CDP captures searchable. |

`after.text` is a literal string, including `|`; selector readiness requires visibility and nonzero opacity. Default and URL target selection skip hidden Speculation Rules `subtype: "prerender"` shadow pages, and `run` re-binds its root page session (and group slot) automatically when clicking a Speculation Rules link promotes the prerendered target and closes the pre-swap socket. Page runs also observe `FedCm.dialogShown` passively (redacting account emails and names) so a timeout caused by an open browser-native federated sign-in chooser reports an explicit user-handoff instruction, and top-level `snapshot` steps record `webmcpTools` when a page registers Chrome 150+ `document.modelContext` tools. `session` scopes CDP, listeners, streams and DOM steps to a flattened session id, or a `$step`/`$event` reference to that id. It cannot combine with `frame`. Subscribe to `Target.attachedToTarget` before attaching or enabling auto-attach, then use its `/sessionId`. Child listeners filter that session's events. Inspect target ownership: detaching an auto-attached worker uses `Target.detachFromTarget` in its parent page session. Caller-created sessions remain caller-owned; explicitly detach when finished.

The agent owns decisions: inspect the current page, choose the control whose observed role/name or destination advances the goal, execute only the known transition, and verify its effect. After a menu, navigation or frame change, inspect the new state before choosing the next transition. Stop on ambiguous targets or missing authorization. A plan executes explicit steps; it does not infer user intent or choose an unseen destination.

Each run appends `running` and terminal step records to `browser-steps.jsonl`. A trailing `running` record after interruption means the outcome is unknown: inspect the page before retrying a mutation. This journal preserves progress; it does not automatically resume a plan. Network-monitor events append to `events.ndjson` during observation, so emitted events remain available if final HAR or summary generation fails. These files survive process interruption; they do not guarantee power-loss durability or collect events between calls.

CDP parameters can reference earlier results: `{"$step": 2, "pointer": "/root/nodeId"}`. The `pointer` is relative to the raw CDP response of that step, exactly as Chrome returns it: `DOM.getDocument` gives `/root/nodeId`, `DOM.querySelector` `/nodeId`, `DOM.resolveNode` `/object/objectId`, `Runtime.evaluate` `/result/objectId` (Chrome nests it there), `CSS.getComputedStyleForNode` `/computedStyle/0/name`. Nothing is added around the response, so a leading `/result` is right only when Chrome's own response has a `result` key. An unresolvable reference fails with the step number, the pointer tried, the step's top-level keys (up to 12) and this shape. Event references use `{"$event":"trace","pointer":"/stream"}` after a matching event. These replace custom glue code for object handles, trace streams, console/network/worker events and chained protocol commands. Subscribe before triggering the event; inspect the installed schema for required enable commands. Stream artifacts disclose their observation boundary and preserve every event, including those that did not match the wait predicate.

A trace flow can use `listen Tracing.tracingComplete` → `cdp Tracing.start` with `transferMode: ReturnAsStream` → `cdp Tracing.end` → `waitEvent` → `readStream` using the event's `/stream`. Every chunk through EOF is saved in order. Decode base64-encoded data per chunk, otherwise UTF-8, then concatenate the bytes. Application-specific algorithms can still require custom logic. On a command timeout the flow stops and reports uncertain mutation outcome; retry per [bounded retry](recovery.md#bounded-retry).

## Query before paging

Typed CLI/MCP execution replies return direct `data`, a compact `flow` or an inline `snapshot`, plus `files` (artifact paths) and `evidence` (the capture manifest); progress logs stay in saved files. Follow `next.artifacts` for files beyond the first 8. To filter inventory, start a fresh `query` on the manifest's `/artifacts` array (`file` = `evidence`); do not change filters on an existing cursor. `next.findings` reads warnings beyond the first 5, and the manifest includes all details. Reader results are direct `data` pages. Every package continuation is `{tool,query}`: call MCP with `{name:tool,arguments:query}`, or typed CLI `<tool> --input file --json` with that query as the file content.

For web content and arbitrary CDP text, use Octocode on the returned `files`/`evidence` paths. Supply a task-specific literal; set `includeHidden`, `includeIgnored` and `defaultExcludes: false` because artifacts are hidden and ignored. Run from the capture workspace. Inspect Octocode's live schema before constructing an unfamiliar query.

```sh
npx -y octocode-mcp localSearch '{"queries":[{"path":"<capture-directory>","matchString":["<task anchor>"],"regexEngine":"literal","includeHidden":true,"includeIgnored":true,"defaultExcludes":false}]}'
npx -y octocode-mcp localFetch '{"queries":[{"path":"<observed-result-file>","ranges":[{"startLine":1,"endLine":40}]}]}'
```

Use indexed `query` for arrays, JSONL, HAR `/log/entries`, or a CDP array such as `/result/value`: filter before paging, choose a small page only when useful, and copy its digest-pinned next call unchanged. Use `artifact` for selected objects, text or binary sources. Local tools provide their own complete matches, exact line anchors, read leads and continuations; the browser package delegates that search rather than copying native tool logic.

```bash
octocode-browser-tools /cli query --file /absolute/live-network.har --pointer /log/entries --where '[{"path":"/response/status","op":"gte","value":400}]' --limit 20
octocode-browser-tools /cli query --file /absolute/events.jsonl --format jsonl --where '[{"path":"/type","op":"eq","value":"input"}]'
```

Predicates use JSON pointers with `eq`, `ne` (eq negated), `contains`, `gte`, `lte`, or `exists`. Multiple predicates are ANDed. `exists` takes an optional boolean `value` (default `true`; `false` means absent), every other op needs `value`; numeric comparisons accept a number or an integer string for large integers. Matching rows retain original source index and pointer. `--select '["/request/url","/response/status"]'` explicitly requests projection; original evidence remains in the source. Missing projected fields appear as null and can be distinguished in that source.

The first row query builds a reusable offset index before pagination. In raw helper output, every matching row is reachable through `next.continue`; typed CLI/MCP maps it to `next.tool` and `next.query`. Oversized rows provide another executable continuation to their full value. A source digest pins continuations, and index/oversized row corruption fails. JSON envelopes and JSONL stream; selected JSON rows are parsed one at a time. The offset index is stored on disk. Memory follows the largest selected row, nesting and key size, rather than the whole array. Duplicate selected JSON paths fail as ambiguous. Each call hashes the source and index for integrity, so index reuse saves parsing/filtering, not all I/O. A JSON object/scalar is one row by default; use `query` with `offset`/`length` for a bounded [selected JSON, text or binary window](evidence-files.md). Selected JSON windows use a separate streaming rendering index and do not need to parse a large value into memory.

Next: a flow needs custom logic → [script patterns](script-patterns.md); a target or wait fails → [recovery](recovery.md).
