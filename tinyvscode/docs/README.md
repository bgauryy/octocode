# `tinyeditor` documentation

`tinyeditor` combines local editing, line-level Git staging, persistent terminals, language servers, signed WebAssembly plugins, and coding-agent integration in one native Rust binary.

## For users

| Guide | Covers |
|---|---|
| [Quick start](../README.md) | Install, feature overview, agent connections, measured size, and `~/.tinyeditor`. |
| [Workbench layout](WORKBENCH.md) | Activity rail, sidebars, editor, agent panel, terminals and navigation. |
| [Keyboard shortcuts](../Keys.md) | Default bindings and customization. |
| [Features and workflows](FEATURES.md) | Editing, workspaces, Git, search, debugging, terminals, LSP, agent chat, hooks, plugins, headless operation and settings. |
| [Configuration](CONFIGURATION.md) | Defaults, limits, stack and agent profiles, Pi discovery, MCP grants, plugin settings and debugger setup. |
| [Debugger](DEBUGGING.md) | Bundled JS/TS, optional adapters, launch/attach, breakpoints, stepping and the implemented Tiny Agent tool. |
| [Debugger validation](DEBUGGER_VALIDATION.md) | Real Next.js source-tree checks, feature coverage, timings, release size and remaining limits. |
| [Coding agents](AGENTS.md) | Direct API models, CLI chat, ACP, Codex app-server, Pi models.json, MCP tools, sessions, skills, A2A, swarms, permissions and CoW sandboxes. |
| [Execution isolation](isolation.md) | Wasm hooks/codemods, packaged hook integrity, plugin capabilities, script sandboxes and limits. |
| [Tiny Agent Wasm hooks](AGENT_HOOKS.md) | Before/after tool checks, profile configuration, pure ABI, failure behavior and a tested example. |
| [Release tinyeditor](RELEASING.md) | Desktop installers (`.dmg`, `.tar.gz`, `.zip`) and release publishing steps. |

## For the dev team

| Guide | Covers |
|---|---|
| [Engineering rules](../AGENTS.md) | 10-crate ownership, build-slot commands, release ceilings, and code standards. |
| [Behavioral testing](TESTING.md) | Widget events, disk workflows, native E2E, debugger subprocess checks, coverage boundaries and performance evidence. |
| [Feature audit](FEATURE_AUDIT.md) | Code-backed ratings, executed checks, and explicit platform/integration coverage gaps. |
| [Architecture and efficiency](ARCHITECTURE.md) | Process modes, crate boundaries, warm-workspace model, runtime flows, and memory/CPU bounds. |
| [Wasm efficiency review](WASM_EFFICIENCY.md) | Measured Wasm calls, memory ownership, read/cache/queue findings and Rust/OS optimization tradeoffs. |
| [LSP and highlighting validation](LSP_HIGHLIGHT_VALIDATION.md) | Verified language-server flows, syntax-cache behavior, semantic overlays and actual test coverage. |
| [Native design system](DESIGN_SYSTEM.md) | Shared spacing, surfaces, typography, motion, notifications and component validation. |
| [UX component audit](UX_COMPONENT_AUDIT.md) | Research-backed motion, input, typography and alignment review, behavioral regressions and native scene coverage. |
| [Interaction and accessibility validation](UX_FOLLOWUP_VALIDATION.md) | Native keyboard/accessibility checks, chat states and release measurements. |
| [Rendering system and review](RENDERING.md) | Native rendering flow, cache and worker lifetimes, efficiency limits, benchmark boundaries, verified tests and prioritized improvements. |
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
