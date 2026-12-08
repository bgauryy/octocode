# `tinyeditor` documentation

`tinyeditor` combines fast local editing, line-level Git staging, persistent terminals, language servers, sandboxed WebAssembly plugins, and native coding-agent integration in one native binary—without Electron, Node.js, or a bundled browser engine.

| Guide | What it covers |
|---|---|
| [Release tinyeditor](RELEASING.md) | Release files, install script, and the GitHub Actions publish steps. |
| [Features and workflows](FEATURES.md) | Editor aids, workspaces and roots, Source Control, search, persistent terminals, language servers, themes, and `config.toml` settings. |
| [Architecture, roots, flows, and efficiency](ARCHITECTURE.md) | Process modes, crate boundaries, multi-root and warm-workspace model, end-to-end data flows, and memory/CPU efficiency design. |
| [Coding agents (MCP, ACP, and sandboxes)](AGENTS.md) | Connecting Claude, Codex, Cursor, or ACP agents, all 10 MCP tools, `expectedRevision` safety, changeset revert, build QoS, and CoW sandboxes. |
| [Plugin platform (`manifest_version = 1`)](PLUGINS.md) | Package layout, Ed25519 signing, permissions, WebAssembly ABI, `tiny.call` host operations, UI slots, events, and MCP plugin tools. |
| [Quick start and shortcuts](../README.md) | Launch flags, keyboard shortcuts, and home directory overview. |
| [Contributor and agent engineering rules](../AGENTS.md) | Crate ownership, build-slot commands, release ceilings, and code rules. |
| [VS Code benchmarks and results](../benchmark/README.md) | All-workload candlestick benchmark, [2026-12-08 measured results](../benchmark/VSCODE_COMPARISSON_RESULTS_2026-12-08.md), [reproducible runbook](../benchmark/VSCODE_COMPARISSON.md), [budget history](PERFORMANCE_RUNS.md), and [resource bounds](RESOURCE_DESIGN.md). |
