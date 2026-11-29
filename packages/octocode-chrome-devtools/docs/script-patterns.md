# Custom script patterns

> MCP note: the default `--mcp` surface is the research preset. Outside it (`script`), use `--mcp --preset full` or the typed `/cli` and `/raw` commands. Typed `script` input is `{file, acknowledge: true, connection?}`: the module runs custom code with full CDP access, so run it only for the user's task and with their consent.

Use a script when a task needs runtime branching, traversal or an algorithm that an ordinary plan cannot express. Known dependent commands already compose with `cdp`, `$step`, `listen`, `$event` and `readStream`; use those before adding custom code. Host-side `script` runs a module; page-side `evaluate` runs an expression in the selected page realm. They have different access and scope.

The module exports `async function run(cdp)`. The runner provides `cdp.send(method, params, sessionId?)`, `cdp.on(event, fn)`, `cdp.off(event, fn)`, `cdp.targetInfo`, and `cdp.outputDir`. Prefer `cdp.saveArtifact` below for complete output. The runner restricts filesystem writes, blocks child processes and workers, and limits network access to loopback. Use trusted scripts. Staged helpers live in `<cwd>/.octocode/octocode-chrome-devtools/tmp/helpers/`; import only the helper needed by the task using its absolute file URL. A script may write only under `cdp.outputDir`, the session metadata folder and its `TMPDIR` (`.octocode/octocode-chrome-devtools/tmp/tmp/`). These are implementation-facing interfaces; use the public plan and capture commands when their behavior fits.

## Choose the flow

Read the live schema with `await cdp.protocol()`. Choose the target and methods that answer the question, attach listeners, act, wait for the required condition, verify, save full evidence, then clean up. Use a recipe only when its behavior and observation window fit. Custom scripts can use any schema method through `cdp.send`.

Use `cdp.saveArtifact('capture.json', result)` for JSON, or pass `text`/`binary` as its third argument. It refuses overwrites and prints a lossless paging command. For streamed captures, append every chunk to a file under `cdp.outputDir`, wait for completion, then emit `octocode-chrome-devtools /raw artifact --file <path> --format text` (or `--format binary`). Save console, exceptions, raw events, DOM, storage and trace data the same way; summaries are indexes into that evidence.

## Timing

- Attach listeners before acting. `--new-tab <url>` loads before `run` starts, so for load evidence `Page.navigate` (or `Page.reload`, as the template does) after attaching listeners.
- **Content ready**: wait for the specific selector, text, or application state needed by the next action. Document `interactive` only establishes a usable document; it does not prove a SPA has finished rendering. Network idle is a separate signal, and polling or background traffic may prevent it. Always bound waits and report the unmet condition.
- **Network quiet**: use only when the task requires it. Track requests by session and request ID, state which request types count, and retain pending requests when the deadline ends. Quiet traffic is not proof of an application outcome.
- **Wait for element**: prefer a plan `wait` or `act` with a task-specific condition. Custom code must preserve scoped lookup, visibility, disabled/inert state and the applicable deadline; existence alone is insufficient for input.
- **Input**: prefer built-in `act` or native `Input` methods. A coordinate-only helper does not provide selector actionability or prove the intended outcome. Use a minimal page mutation only when the native protocol lacks the operation, and verify its result.

## Observe an action and its requests together

For network metadata, a `run` plan with `observe.network:true` already installs capture before its steps. Use this custom recipe composition only when the task needs the HAR monitor's specific behavior and an `onReady` callback.

Import the canonical modules using their absolute file URLs in a custom runner script:

```js
import { run as monitor } from '/absolute/package/dist/engine/cdp-checks/live-har-monitor.mjs';
import { run as act } from '/absolute/package/dist/engine/cdp-checks/dom-operations-check.mjs';
export async function run(cdp) {
  await monitor(cdp, { onReady: () => act(cdp) });
}
```

Set `DOM_ROLE`, `DOM_NAME`, `DOM_ACTION`, the expected `DOM_WAIT_TEXT`, and `DOM_TRACE_EVENTS=1`. The monitor installs listeners before invoking the action, then observes for `MONITOR_MS`. Event traces include epoch timestamps and `isTrusted`, so they can be aligned with HAR request times. Traces omit typed characters; captured requests can still contain sensitive data.

Waits after an action search the target's document or shadow root, including accessible child frames. For isolated cross-origin frames, select the reported frame target and capture its own refs. Related iframe network sessions are attached automatically; coverage explicitly reports attachment errors and possible missed initial requests.

## Browser surfaces

- **Shadow DOM**: discover roots with native `DOM.getDocument`/`DOM.describeNode` and `pierce:true`, then query the intended root by node identity. `DOM.querySelector` does not implicitly cross shadow roots. Return selected evidence rather than an unsolicited DOM dump.
- **Upload**: use `DOM.setFileInputFiles` with absolute paths and the observed input node; verify the resulting files and application state.
- **Workers / service workers**: Target auto-attach; keep `{targetId, sessionId, url, role}` per target.
- **WebSocket**: Network events `webSocketCreated`/`FrameSent`/`FrameReceived`/`Closed`.
- **Source maps**: `createSourceMapResolver(cdp)` before navigation, `await settle()`, then `resolve(scriptId, line, col)`; `printSummary()` emits `[SOURCEMAP]`. It is the one helper allowed real outbound HTTP(S).
- **Event listeners**: `DOMDebugger.getEventListeners({objectId})` maps handlers on vanilla sites; frameworks show one delegated root listener.

## Observation

- **Web vitals**: inject PerformanceObserver before navigation; report missing support as uncertainty.
- **Heap**: `HeapProfiler.takeHeapSnapshot` with `addHeapSnapshotChunk`.
- **Security**: `Security`/`Audits` listeners before navigation.

Next: domain order and methods → `cdp-protocol.md`; failures → `recovery.md`.

Release every listener, stream and session the script creates in `finally`. Do not detach caller-owned sessions or disable another capture's domains. A timed-out mutation may already have applied; save the failure and inspect before retrying.
