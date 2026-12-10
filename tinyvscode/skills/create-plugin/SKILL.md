---
name: create-plugin
description: "Load this skill first when asked to create, extend, test, install, or package a tinyeditor plugin, including UI or headless Wasm tools and bundled skills, hooks or themes. Produces a validated package and instructions for activating its contributions."
---

# Create a tinyeditor plugin

Deliver a working package, focused tests and exact install/use instructions. Use Manifest v1 unless porting a legacy guest. Infer the ID, destination and capabilities from the request; ask only for missing choices that affect implementation. Keep development sources outside the installed plugins directory.

## Choose the route

Read only the guides needed by the requested features. All required guides and tooling travel with this skill.

| Need | Guide |
|---|---|
| Manifest, permissions, language highlighting, brackets, snippets, LSP or debugger | [Manifest](references/manifest-and-permissions.md) and the bundled [complete schema](assets/plugin-manifest-v1.schema.json) |
| Panels, icons/images, footer, menus, shortcuts, forms, events or settings | [UI and events](references/data-ui-and-events.md) |
| Guest logic, memory ownership and exports | [Wasm ABI](references/wasm-and-abi.md) |
| Files, buffers, Git, storage, networking, diagnostics or terminal proposals | [All host calls](references/host-api.md) |
| GUI or headless tools exposed to Tiny Agent/MCP; signing and distribution | [Agent tools and packaging](references/agent-and-publishing.md) |
| External MCP servers or discoverable skills | [Agent integrations](references/agent-integrations.md) |
| Tool-policy hooks or color themes | [Hooks and themes](references/hooks-and-themes.md) |
| Build, install, update, use, test or remove the result | [Delivery checks](references/build-install-test.md) |

## Execute

1. Choose `panel`, `net`, `agent`, `full` or `data`; use `legacy-v4` only for legacy work. `agent` includes UI: remove its view/status/UI calls and permission for a tool-only guest. `full` is a starting point, not every supported feature.
2. Scaffold with `node <skill-folder>/scripts/plugin-tool.mjs init --dir <dir> --id <id> --name "<Title>" --template <template>`. Add `--permissions <csv>` and `--hosts <csv>` when needed; retain only capabilities the implementation uses.
3. Implement the requested declarations and handlers using the relevant guides. Read errors from host calls; do not treat an unavailable UI operation or a terminal proposal as execution.
4. Build, validate and exercise the actual requested surface using the delivery guide. Test refusals as well as success. Install when the request authorizes it; use an isolated editor home for test installs.
5. For distribution, sign after the final asset change, validate strictly, then pack. Never include a private signing key.
6. Report package path, activation steps, checks passed and untested surfaces. Distinguish plugin install from separate skill, MCP, hook and theme setup.

## Boundaries

`[[server]]` declares an LSP server, not MCP. Installing a package does not register external MCP servers or activate bundled skills, hooks or themes. Plugins cannot replace native chat UI, register model providers, run VS Code JavaScript, or inject arbitrary native widgets. A headless host executes agent tools; it does not run GUI event subscriptions as a background scheduler.
