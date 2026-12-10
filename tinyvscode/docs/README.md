# `tinyeditor` documentation

`tinyeditor` combines local editing, line-level Git staging, persistent terminals, language servers, signed WebAssembly plugins, and coding-agent integration in one native Rust binary.

## For users

| Guide | Covers |
|---|---|
| [Quick start](../README.md) | Install, the workbench, size, shortcuts, and `~/.tinyeditor`. |
| [Features and workflows](FEATURES.md) | Editing aids, multi-root workspaces, Source Control, search, persistent terminals, LSP, themes, and `config.toml` settings. |
| [Debugger](DEBUGGING.md) | Launch, attach, breakpoints, stepping, validation, and the proposed Tiny Agent integration. |
| [Coding agents](AGENTS.md) | Connecting Tiny Agent, Claude, Codex, Gemini, and Cursor; all 11 workspace MCP tools, A2A hub, and swarms; permissions; and CoW sandboxes. |
| [Release tinyeditor](RELEASING.md) | Desktop installers (`.dmg`, `.tar.gz`, `.zip`) and release publishing steps. |

## For the dev team

| Guide | Covers |
|---|---|
| [Engineering rules](../AGENTS.md) | 10-crate ownership, build-slot commands, release ceilings, and code standards. |
| [Behavioral testing](TESTING.md) | Widget events, disk workflows, native E2E, debugger subprocess checks, coverage boundaries and performance evidence. |
| [Feature audit](FEATURE_AUDIT.md) | Code-backed ratings, executed checks, and explicit platform/integration coverage gaps. |
| [Architecture and efficiency](ARCHITECTURE.md) | Process modes, crate boundaries, warm-workspace model, runtime flows, and memory/CPU bounds. |
| [Plugin platform (`manifest_version = 1`)](PLUGINS.md) | Package layout, Ed25519 signing, `wasmi` ABI, `tiny.call` host operations, and [`create-plugin`](../skills/create-plugin/SKILL.md). |
| [create-plugin toolkit](../skills/create-plugin/README.md) | `plugin-tool.mjs`: scaffold, validate, sign, pack. |
| [Manifest and permissions](../skills/create-plugin/references/manifest-and-permissions.md) | `plugin.toml`, grants, and data packs. |
| [UI, storage, and events](../skills/create-plugin/references/data-ui-and-events.md) | Panels, forms, `PLUGIN_KV`, and triggers. |
| [WebAssembly ABI](../skills/create-plugin/references/wasm-and-abi.md) | `tiny_alloc`, `tiny_view`, `tiny_event`, and `tiny.call`. |
| [Agent tools and publishing](../skills/create-plugin/references/agent-and-publishing.md) | `[[agent.tool]]`, Ed25519 signing, and the catalog. |
| [`tiny-agent` architecture](../crates/tiny-agent/TINY_AGENT.md) | 7-domain DAG, trust envelopes, `globset` permissions, A2A hub & CoW `swarm`, circuit breakers, auto-compaction, providers, and tool extension points. |
| [Benchmarks vs VS Code](../benchmark/README.md) | Head-to-head results, microbenchmarks, `scripts/budget.sh` gates, and [comparison methodology](../benchmark/VSCODE_COMPARISSON.md). |
| [Bundled themes](../crates/tiny-app/themes/README.md) | The 13 theme files. |
| [Bundled fonts](../crates/tiny-ui/assets/fonts/README.md) | Inter, Hack, and the icon font. |
