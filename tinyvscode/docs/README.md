# `tinyeditor` documentation

`tinyeditor` combines local editing, line-level Git staging, persistent terminals, language servers, signed WebAssembly plugins, and coding-agent integration in one native Rust binary.

## For users

| Guide | Covers |
|---|---|
| [Quick start and shortcuts](../README.md) | CLI modes, `tinyeditor` vs VS Code summary, capabilities, keyboard shortcuts, and `~/.tinyeditor` layout. |
| [Features and workflows](FEATURES.md) | Editing aids, multi-root workspaces, Source Control, search, persistent terminals, LSP, themes, and `config.toml` settings. |
| [Coding agents](AGENTS.md) | Connecting Tiny Agent, Claude, Codex, Gemini, and Cursor; all 12 MCP tools; permissions; and CoW sandboxes. |
| [Release tinyeditor](RELEASING.md) | Desktop installers (`.dmg`, `.tar.gz`, `.zip`) and release publishing steps. |

## For the dev team

| Guide | Covers |
|---|---|
| [Engineering rules](../AGENTS.md) | 10-crate ownership, build-slot commands, release ceilings, and code standards. |
| [Architecture and efficiency](ARCHITECTURE.md) | Process modes, crate boundaries, warm-workspace model, runtime flows, and memory/CPU bounds. |
| [Plugin platform (`manifest_version = 1`)](PLUGINS.md) | Package layout, Ed25519 signing, `wasmi` ABI, `tiny.call` host operations, and [`create-plugin`](../skills/create-plugin/SKILL.md). |
| [`tiny-agent` architecture](../crates/tiny-agent/TINY_AGENT.md) | 7-domain DAG, trust envelopes, `globset` permissions, providers, and tool extension points. |
| [Benchmarks vs VS Code](../benchmark/README.md) | Head-to-head results, microbenchmarks, `scripts/budget.sh` gates, and [comparison methodology](../benchmark/VSCODE_COMPARISSON.md). |
