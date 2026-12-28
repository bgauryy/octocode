# Browser verification

## Run from a checkout

Use `packages/octocode-browser-tools` in a repository checkout with workspace dependencies installed. Run `yarn build` first. The npm package ships the [browser guide](firefox.md) and CLI. The tests and verification scripts live in the repository.

### Safari on macOS

Follow [Safari setup](firefox.md#safari-macos-safaridriver) before running the live test. The first command uses a simulated WebDriver. The second opens a visible Safari window on a local test page using Apple's driver.

```sh
node ../../scripts/test-tmp.mjs node --test tests/unit/safari-webdriver.test.mjs
OCTOCODE_TEST_SAFARI=1 OCTOCODE_SAFARIDRIVER_PATH=/usr/bin/safaridriver node ../../scripts/test-tmp.mjs node --test tests/unit/safari-real-browser.test.mjs
```

For live evidence, require one passing test with zero skips. It checks a snapshot, fills a form, clicks a button, waits for the greeting, extracts rows, saves a PNG, checks the tab URL and verifies that Safari refuses a CDP request. Cleanup must stop the host and driver. If Safari refuses to create a session, check **Allow remote automation** before retrying.

### Chrome

The [scenario index](https://github.com/bgauryy/octocode/blob/b432b90b6c8c3f5a80e0f60774c61f1c5a17b1a3/packages/octocode-browser-tools/tools/browser-verification-cases.mjs) maps the following checks to Node.js test suites.

```sh
node tools/verify-browser.mjs --check
node tools/verify-browser.mjs --list frames workers storage downloads
node tools/verify-browser.mjs --run
node tools/verify-browser.mjs --run frames input
```

`--check` and `--list` run offline without launching Chrome. `--run` wraps execution in the repository temp harness, verifies `Browser.getVersion` against a live Chrome preflight, uses isolated fixture credentials only, and fails release proof on any launch failure, failed/cancelled/skipped/pending test, or missing test summary. Run with `NODE_OPTIONS` and `NODE_TEST_CONTEXT` unset (the runner rejects injected Node flags so tests cannot be silently filtered).

| Scenario | Verified invariant |
| --- | --- |
| Navigation | Delayed `after` postconditions resolve before subsequent steps; `optional` failures remain explicit. |
| Frames | Inline-frame actions preserve document identity without mutating parent controls; frame and shadow HTML save cleanly. |
| Workers | Dedicated and nested workers retain session/parent provenance; unrelated workers stay outside scoped captures. |
| Storage | Values redact by default; active service workers resolve under the root page's storage key. |
| Downloads | Concurrent same-named downloads save distinct SHA-256-verified files. |
| Network | HTTP, WebSocket, and SSE capture, header/cookie redaction, offline mode, and `Fetch` mocks match wire state. |
| Sources | Scripts and regular/indexed source maps preserve bytes, mappings, safe paths, and foreign-origin refusal. |
| Input | `fill`, `select`, `focus`, keyboard shortcuts, and dialogs verify post-state without focus-trap leakage. |
| Evidence | Bounded replies and `$step`/`$event` JSON pointers reconstruct saved artifacts losslessly. |

## Scope and benchmark discipline

- **Suite boundaries**: Unrelated shared/service workers require explicit target selection. Deterministic unit tests (`tests/unit/`) cover protocol edge cases; when a sandbox blocks loopback sockets (`EPERM`) or Chrome launch, report live verification as unrun rather than passing.
- **Sandbox ceiling**: Typed `check` and `script` enforce a 5-minute sandbox timeout (`--script-timeout` is `/raw`-only), whereas `run` and `flow` follow per-step deadlines and `observe.afterMs`.
- **Paired comparisons**: Reset the fixture and profile per run, keep prompts/assertions identical, count serialized tokens with one named tokenizer, and report tool calls, retries, elapsed wall/engine time, wire bytes, and unread artifact scope separately ([comparison report](https://github.com/bgauryy/octocode/blob/b432b90b6c8c3f5a80e0f60774c61f1c5a17b1a3/packages/octocode-browser-tools/benchmark/COMPARISON.md)).
