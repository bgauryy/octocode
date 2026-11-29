# Browser verification

The scenario inventory is [`tools/browser-verification-cases.mjs`](../tools/browser-verification-cases.mjs). It maps user outcomes to existing `node:test` files and records coverage limits. A scenario being present means an executable check exists, not that it passed on the current machine.

From this package, after `yarn build`:

```sh
node tools/verify-browser.mjs --check
node tools/verify-browser.mjs --list frames workers storage downloads
node tools/verify-browser.mjs --run
node tools/verify-browser.mjs --run frames input
```

`--check` and `--list` do not launch Chrome or bind a socket. `--run` uses the repository test-temp wrapper, then the existing fresh-profile MCP fixture. The preflight must receive `Browser.getVersion` from an actual Chrome before the selected tests run. A missing browser, launch failure, failed test, cancellation, skipped test, TODO or missing test summary fails release proof. The wrapper owns temporary files and child cleanup; it forwards cancellation to its owned process. The checks use fixture credentials only and never attach to a personal profile.

Run release proof with `NODE_OPTIONS` and `NODE_TEST_CONTEXT` unset. Injected Node options can filter, shard or replace test execution without reporting skipped tests. The runner rejects all injected options, including otherwise harmless memory flags, before preflight and before accepting results. Select scenarios through the runner's explicit arguments.

| Scenario   | Observable result                                                                                                                         |
| ---------- | ----------------------------------------------------------------------------------------------------------------------------------------- |
| Navigation | A delayed application postcondition is satisfied before the next action; optional failures remain explicit.                               |
| Frames     | Inline frame actions preserve the selected document identity; parent controls remain unchanged; frame and shadow evidence is saved.       |
| Workers    | Dedicated and nested workers carry session and parent provenance; unrelated workers stay outside the capture; domain support is explicit. |
| Storage    | Values are redacted by default; an activated service worker is found through the selected page's storage key.                             |
| Downloads  | Concurrent downloads with the same suggested name produce distinct files with exact bytes and hashes. Missing events fail the check.      |
| Network    | HTTP, WebSocket and SSE evidence, credential redaction, offline behavior and request modifications are checked.                           |
| Sources    | Scripts and source maps retain their bytes and mappings, with safe output paths and foreign-map refusal.                                  |
| Input      | Fill, select, focus, keyboard input and dialogs have observable outcomes; a focus trap cannot redirect keystrokes.                        |
| Evidence   | Compact replies lead to saved evidence and raw CDP response pointers resolve correctly.                                                   |

The suite does not establish exhaustive browser or site coverage. Shared/service workers without a protocol-reported parent relationship need explicit selection. Closed shadow roots, all storage partition combinations, composition and every HTML control remain separate work. Deterministic tests cover loader correlation, no-progress pagination, failed acknowledgements and other failure states that are difficult to reproduce reliably with wall-clock timing.

For a same-task comparison, reset the fixture and owned profile for each run. Keep the initial page, target, requested result, authorization and final assertions identical. Record successful outcomes, tool calls, retries, elapsed time, input bytes, response bytes, artifact bytes and follow-up reads separately. Count tokens with the same named tokenizer over the complete serialized messages. A characters-per-token estimate is an estimate; artifact offloading is not evidence deletion. Report unread artifact scope and failed or skipped scenarios, and compare only runs that satisfy the same assertions.

Typed `check` and `script` currently retain a five-minute sandbox limit. Their strict public schemas do not expose an aggregate deadline. The engine's raw `--script-timeout` flag is not a typed tool option. A configurable typed deadline requires a core-owned contract change and consistent invocation/sandbox handling. Plans and flow runs instead use their step deadlines and observation window, with caller cancellation still available.

During the current audit, live verification was blocked: loopback bind returned `EPERM`, and a normal-security Chrome pipe launch exited `SIGABRT` before the protocol handshake with no stderr. The reason for that abort is unknown. No weaker security settings were tried. The new live cases are authored but unrun here; deterministic results must not be reported as live-browser proof.
