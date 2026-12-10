# Hooks and themes

Ship these as package assets, then give the user the separate activation steps. Neither adds a manifest registration key.

## Pure tool hook

Build a zero-import Wasm module exporting `memory`, `alloc(i32) -> i32` and `eval(i32, i32) -> i64`. `eval` returns packed `(pointer << 32) | length` pointing to UTF-8 JSON. It cannot call `tiny.call`, WASI, files or network APIs. Each call gets a fresh instance, with 2 MiB module, 64 MiB memory, 200 million fuel and 4 MiB input/output limits.

Input includes `version: 1`, `event: "before-tool" | "after-tool"`, and `tool: {id, name, arguments}`; after-hooks also receive `outcome: {result}` or `{error}`. Return `{"decision":"allow","message":"optional text"}` or use `"deny"`; unknown fields are rejected.

Package the module at `hooks/check.wasm`. After installing the plugin, add to an existing personal Tiny Agent API profile:

```toml
[[agent.profiles.local.hooks]]
event = "before-tool"
plugin = "my-plugin"
wasm_path = "hooks/check.wasm"
tools = ["write", "edit"]
```

Or use **Settings → API Providers & Models → profile → Tiny Agent hooks → Add hook → Installed plugin module**. Save and reconnect. Remove the hook and reconnect to disable it. CLI/ACP profiles use their own hook systems.

Before-hooks can block; denial, invalid output or load failure prevents the tool from running. After-hooks report without undoing the operation. Filters match routed tool names; external MCP reaches `mcp`. Empty filters match all tools. Test allow, deny and failure through a trusted workspace connector; loading the Wasm alone does not prove hook dispatch.

## Theme

Write a TOML theme, or a VS Code color theme in JSON/JSONC (maximum 4 MiB):

```toml
name = "My Theme"
dark = true
background = "#101827"
panel = "#172338"
text = "#edf5ff"
accent = "#55e0c0"
```

Other TOML keys: `weak_text`, `border`, `added`, `removed`, `modified`, `ai`; `[terminal]` accepts `foreground`, `background`, the eight ANSI names and their `bright_` variants. Unset colors inherit defaults; readability adjustments can change colors.

Copy the file directly into `$TINYEDITOR_HOME/themes/` (default `~/.tinyeditor/themes/`), then choose its name in the theme picker or set `theme = "My Theme"` in personal `config.toml`. Alternatively `tinyeditor --install /absolute/theme.vsix` or an unpacked VS Code extension folder imports theme colors, without executing JavaScript. Verify picker discovery and visible selection. Headless processes have no UI to recolor.
