# Recovery

Load when a step, launch, or protocol call fails or times out. Fix the root cause before retrying.

## Bounded retry

1. **Inspect first**: Read `flow.failure.diagnostics`, `browser-steps.jsonl`, and saved artifacts. Any mutating step (`click`, `fill`, `type`, `press`, submit, side-effecting `goto`) that failed, timed out, or was cancelled has an uncertain outcome (`outcomeUncertain`) until live state proves whether it applied.
2. **Change the cause**: Retry only after fixing the blocker (refreshed `ref`, dismissed overlay, longer `timeoutMs`, enabled domain) and confirming the mutation did not already take effect.
3. **Cap at one retry**: Stop after a single modified retry of the same step and report unresolved blockers as an SBAR (situation, background, assessment, recommendation).

## Launch and session

| Symptom | Fix |
| --- | --- |
| `Chrome not running on port` / `No page targets` | Run `open` first, or pass `connection.newTab: "about:blank"`. |
| `defaultBrowser` rejects `DOM.*` / `Accessibility.*` / `Input.*` on macOS | Enable `chrome://inspect/#remote-debugging` (Chrome 144+) or load `extension/` so the bridge upgrades from macOS JXA (`goto` + `evaluate`) to full CDP. |
| `Page.navigate` times out everywhere | On an owned isolated browser, run `cleanup` then `open` once; never close an unrelated user browser. |
| `open`, `cleanup` or `proxy` refuses (`data.status: "ERROR"`) | A refusal is always an error reply: `ok: false` (MCP `isError`, CLI exit non-zero), `error` = `data.message`, and the engine's `data`. Fix what the message names (run `open` on that port, give consent, `proxy stop` the running proxy), then retry. |
| `NO_TRACKED_SESSION` (`NOT_PACKAGE_PROFILE` / `NO_SESSION_FILE`) | `cleanup` refuses to stop browsers it did not launch, and disposes tracked contexts only on a browser it launched or `open` attached with consent; pick another `port` or close that browser manually. |
| Profile locked during cookie import | Use `cookies.from: "default"` / `{port}` / `{storageState}`, or quit the source browser. |
| Cross-origin OOPIF or worker needed | List `tabs` / `Target.getTargets`, then target its `id`, `targetUrl`, or flattened `session`. |
| Long `check` or `script` stopped at 5 minutes | Typed `check`/`script` enforce a `300000` ms sandbox ceiling; pass `--script-timeout <ms>` through `/raw` for longer authorized captures (`--timeout` caps single CDP calls at `60000` ms). |

## Plan and interaction runs

| Symptom | Fix |
| --- | --- |
| `STALE_SNAPSHOT_REF` / `DOM_BLOCKED not visible` | Take a fresh `snapshot` or use `[NEW]` refs emitted by the preceding action. |
| `DOM target "selector:<css>" not found within <n>ms` | Nothing matched for the whole step: check the selector against a fresh `snapshot` (`SNAPSHOT_FIND`), or raise `timeoutMs` if the element renders late. The step's `next` reads `dom-step-<n>.json`. |
| `WAIT_TIMEOUT none of <target> appeared within <n>ms [(reason)]` | `<n>` is the time waited, a little under the step `timeoutMs`. With a reason, act on it (open the dialog, scroll the grid); otherwise check the target against a fresh `snapshot` or raise `timeoutMs`. |
| Click blocked by overlay or `pointer-events` | Inspect blocker geometry in `dom-step-<n>.json`, dismiss or wait out the modal/banner, then re-locate. |
| `Browser step budget exhausted during <method>` | Raise step `timeoutMs` (default `waitMs` = `8000` ms) or split the step. |
| `VERIFY_MISMATCH` (framework ignores `fill`) | Retry with `action: "type"` (keystrokes); in custom checks, `DOM_INPUT=js`. |
| Bot/CDN challenge, CAPTCHA, MFA, or FedCM chooser | Hand off to the user in a visible isolated window (`headless: false`) or `defaultBrowser: true` (after consent). |
| Headless font ligature gaps (`Sy tem One`) | Extract static prose with `octocode-scraping` or read DOM attributes/API JSON. |

## Protocol calls

| Symptom | Fix |
| --- | --- |
| `Storage.enable` not found | `Storage` needs no `enable`; call `Storage.*` / `Network.getCookies` directly. |
| `IndexedDB.requestDatabaseNames` fails | Enable `IndexedDB` with matching `securityOrigin`, or run `evaluate` `indexedDB.databases()`. |
| `Network.getResponseBody` empty / evicted | Attach `Network` before navigation (`BODY_URL` in `network-body-har-fetch-check`) and read on `loadingFinished`. |
| Zero DNS/TCP/TLS timings or `null` FCP | Clear cache (`Network.clearBrowserCache`) for cold timings; read paint entries after navigation settles without mixing CDP and `performance.now()` clocks. |
