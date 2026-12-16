# Custom script patterns

Use `script` (`{file, acknowledge: true, connection?}` on MCP and `/cli`) only when a task requires host-side branching or an algorithm that `run` (`cdp`, `$step`, `listen`, `waitEvent`, `readStream`) and `check` cannot express. Page-realm JS expressions belong in `run`'s `evaluate` op instead.

## Runner contract and sandbox

Your module exports `async function run(cdp)`:

- **Provided API**: `cdp.send(method, params, sessionId?)`, `cdp.on(event, fn)`, `cdp.off(event, fn)`, `await cdp.protocol()`, `cdp.targetInfo`, `cdp.outputDir`, and `cdp.saveArtifact(name, data, format?)` (`"json"` default, `"text"`, or `"binary"`, refusing overwrites and printing a lossless `artifact` paging command).
- **Return value**: What `run(cdp)` returns comes back as the reply's `result`, serialized with `JSON.stringify` and never cut. A reply that would pass 16,000 bytes carries `resultBytes` and a `next.read` `query` call instead; follow its `next` pages to read the whole value. Printed output stays in `stdout` (JSON-only output becomes `data`). Returning nothing adds no `result`. A value JSON cannot encode (a cycle, a `BigInt`, a function) fails the call with that reason. The value is page data, so the reply is marked `untrustedContent: true`.
- **Sandbox boundary**: Runs under `node --permission` with networking limited to the connected browser's loopback port (other DevTools listeners need their own consent; a selected tab already on another browser's DevTools endpoint is refused before the module loads, [tabs-and-policy.md](tabs-and-policy.md#attach-attach-true)), no child processes or workers, reads restricted to staged helpers (`<cwd>/.octocode/octocode-browser-tools/tmp/helpers/`), and writes restricted to `cdp.outputDir`, session metadata, and runner `TMPDIR`.

## Timing, composition, and cleanup

- **Subscribe before triggering**: `--new-tab <url>` loads before `run(cdp)` starts; attach listeners first, then call `Page.navigate` or `Page.reload`.
- **Wait on application state**: Prefer visible selectors/text over `document.readyState === "interactive"` or general network silence.
- **Compose canonical checks** when you need `live-har-monitor` wrapped around a custom `onReady` callback:

```js
import { run as monitor } from '/absolute/package/dist/engine/cdp-checks/live-har-monitor.mjs';
import { run as act } from '/absolute/package/dist/engine/cdp-checks/dom-operations-check.mjs';
export async function run(cdp) {
  await monitor(cdp, { onReady: () => act(cdp) });
}
```

- **Browser surfaces**:
  - **Shadow DOM**: Use `DOM.getDocument` / `DOM.describeNode` with `pierce: true` (`DOM.querySelector` does not cross shadow roots).
  - **Uploads**: Use `DOM.setFileInputFiles` with absolute paths on the observed `<input type="file">`.
  - **Workers & OOPIFs**: Enable `Target.setAutoAttach` before activity and track `{targetId, sessionId, url}` per session.
- **Teardown**: Release every listener, `IO` stream, and script-created target session in `finally`. If a mutating call times out, save state and inspect before retrying ([cdp-protocol.md](cdp-protocol.md), [recovery.md](recovery.md)).
