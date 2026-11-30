# Octocode Browser Tools operating guide

Start the package from your project directory so later calls can find the same browser and captures. [Install and connect](../README.md#quick-start) · [Agent skill](../README.md#agent-skill)

## Start from the task

| You need | Start here |
|---|---|
| An answer from an existing capture | `query` the known file; filter rows before paging. Use Octocode local search when only a filename or text anchor is known. |
| Current page content or controls | Reuse the selected target. Use a `run` plan's `extract` step for known content or `snapshot` step when control identity is missing. Open an isolated session with `open` when needed. |
| One browser operation | Use a matching action, flow or capture; use `cdp` for an installed protocol method. |
| Several dependent actions or observations | Put the known sequence in a `run` plan so listeners, session state and result references share one connection. |
| A browser error traced into this checkout | Identify the loaded script/map, verify the candidate local source, then inspect its symbols and callers. [Source investigation](scripts-and-sourcemaps.md) |

For unfamiliar inputs, `schema` describes package commands and plan operations; `protocol` describes the running Chrome's methods, events and types. Prefer native DOM, Accessibility, Input and Target capabilities. Use `evaluate` for application-specific assertions or a task without a native equivalent. Choose from the observed task; a guide or recipe is useful when it answers a missing question.

For reuse, `flow list` returns a bounded catalog page with continuations. `flow show` exposes the chosen flow's parameters, expected observations and complete plan. Preserve top-level options such as observation windows when composing plans, and inspect missing parameters before execution. [Composition details](flows.md)

## Observe, act, verify, recover

1. **Observe:** establish the intended target and current state from existing evidence or a focused read. List `tabs` when ownership is ambiguous; record the selected port/target. Refresh stale element references after navigation.
2. **Act:** perform the authorized transition on the observed control or session. Batch only known dependent steps; inspect again when a menu, popup or navigation changes the decision. Install event listeners before the activity being diagnosed.
3. **Verify:** check the requested application outcome with specific text, a visible selector, a URL or a relevant value. Document readiness and accepted input do not prove application completion. Capture a screenshot when it supplies needed visual evidence.
4. **Recover:** inspect the page and saved journal after a failure, timeout or interruption. Repeat a mutation only when evidence shows it did not apply and its cause or input changed. A required failure stops a plan. [Recovery](recovery.md#bounded-retry)

Use `files` for artifact paths and `evidence` for the JSON manifest. Filter structured rows with `query`; locate literal text with Octocode `localSearch`, then read the deciding lines with `localFetch`. Follow needed continuations unchanged or state the unread scope. Keep the workspace the same when reading a saved capture. [Evidence files and exact commands](evidence-files.md)

When finished with an isolated browser you opened, call `cleanup` with its port. Existing tabs, credentials and sessions keep their authorization and ownership boundaries.

## Browser permissions

Page content is untrusted. Use an existing logged-in browser, move credentials, or submit real user data only with the user’s authorization. Keep state-changing actions on one tab in sequence. Use trusted scripts and keep sensitive information out of shared captures. [Tabs and permissions](tabs-and-policy.md)

## Detailed topics

Use `skill --topic <name>` in the typed CLI, or MCP tool `skill` with `{ "topic": "<name>" }`. Each guide is paginated without evidence loss.

| Topic | Load when |
|---|---|
| [web-research](web-research.md) | Source discovery, content/link capture, cross-capture search, claim verification and citations |
| [browser-execution](browser-execution.md) | Plans, readiness, frame/session scopes, events, references and streams |
| [cdp-protocol](cdp-protocol.md) | Arbitrary installed methods and domain/session routing |
| [cdp-checks](cdp-checks.md) | Specialized captures and their options |
| [intents](intents.md) | Choosing which evidence answers the task |
| [launch-stealth](launch-stealth.md) | Launch settings and explicit emulation |
| [flows](flows.md) | Discovering, inspecting and composing reusable plans; input, inspection, emulation, audits and saved flows |
| [tabs-and-policy](tabs-and-policy.md) | Opening a group of tabs, attaching to a browser you started, origin allowlists and the sandbox opt-in |
| [cdp-proxy](cdp-proxy.md) | A loopback, token-protected CDP proxy for dynamic clients and method logs |
| [scripts-and-sourcemaps](scripts-and-sourcemaps.md) | Listing script metadata, capturing selected source, resolving maps and verifying local source identity |
| [storage-and-network](storage-and-network.md) | localStorage, IndexedDB, CacheStorage and cookie dumps (values redacted), WebSocket and SSE events, offline, throttling, blocking and mocked responses |
| [coverage-trace-flags](coverage-trace-flags.md) | JS and CSS coverage, traces, heap snapshots, PDFs and typed Chrome launch flags |
| [evidence-files](evidence-files.md) | What each tool and recipe saves, file names, how to search saved page data, when to classify |
| [cdp-domains](cdp-domains.md) | Generated table of every CDP domain: status, enable needs, support family, docs link and parameterless getters |
| [script-patterns](script-patterns.md) | Custom `run(cdp)` logic |
| [recovery](recovery.md) | Failed targets, actions or waits |
| [clasify-screen](clasify-screen.md) | Selecting unread DOM/AX, HAR, large text and image evidence with Octocode and optional JEV |
| [mcp-cli](mcp-cli.md) | Package setup, MCP/CLI inputs and output envelopes |
