Load when implementing `src/lib.rs` (`wasm32-unknown-unknown`), calling `tiny.call` host APIs, returning `ViewNode` UI trees, or authoring `pages/*.html` local forms.

# WASM ABI, UI Nodes, and Local Forms

 Plugins compile to `wasm32-unknown-unknown` without WASI (`opt-level = "s"`, `lto = true`, `strip = true`, `panic = "abort"`), capped at `64 MiB` linear memory and `200,000,000` fuel per call. Strings cross the boundary as `(ptr << 32) | len` (`i64`) allocated via `tiny_alloc(len: i32) -> i32`.

**Buffer ownership** (the plugin worker calls exports one at a time; see `docs/PLUGINS.md` §6):
- **Inputs:** the host gets each argument buffer from `tiny_alloc(len)` (allocate exactly `len` bytes, e.g. a zeroed `Box<[u8]>`) and passes `(ptr, len)`. The export owns it and must take it back and free it (`Box::from_raw`), even when it ignores the value. The same holds for a buffer a host import (`tiny.call`) returns packed.
- **Reply:** the packed `(ptr << 32) | len` an export returns points at guest-owned bytes that stay valid only until the next export call; the host copies them immediately. Keep one reusable reply buffer (the scaffold's `REPLY` + `give`); never `leak()` a buffer per call, which grows guest memory for the life of the instance.

## Required WASM boundary (`manifest_version = 1`)

- **Host import (`#[link(wasm_import_module = "tiny")]`):**
  `fn call(op_ptr: *const u8, op_len: usize, json_ptr: *const u8, json_len: usize) -> i64`
- **Plugin exports:**
  - `tiny_alloc(len: i32) -> i32`
  - `tiny_view(id_ptr: i32, id_len: i32) -> i64` — returns status text for `[[status]]` ids or a JSON array of `ViewNode` objects for `[[view]]` ids.
  - `tiny_event(kind_ptr: i32, kind_len: i32, json_ptr: i32, json_len: i32) -> i64` — handles `"command:run"`, `"agent:tool"`, and all `[[on]]` events; returns JSON `{"ok":true, ...}`.

## `tiny.call(op, req_json)` operations

| `op` | Request JSON fields | Response JSON fields |
|---|---|---|
| `fs.read` / `fs.list` | `{"path":"src/lib.rs"}` | `{"ok":true,"text":"..."}` / `{"ok":true,"entries":[...]}` |
| `editor.active` / `editor.read` | `{}` / `{"path":"src/lib.rs"}` | `{"ok":true,"path":"...","revision":7,"dirty":false,"cursor":[0,0],"text":"..."}` |
| `editor.apply_edit` | `{"path":"...","expected_revision":7,"edits":[{"start_line":0,"start_col":0,"end_line":0,"end_col":4,"new_text":"pub "}]}` | `{"ok":true,"revision":8}` or `{"ok":false,"code":"stale_revision"}` |
| `editor.set_diagnostics` | `{"path":"...","items":[{"line":3,"col":0,"end_line":3,"end_col":8,"severity":"warning","message":"..."}]}` | `{"ok":true}` |
| `git.status` / `git.diff` | `{}` / `{"path":"...","staged":false}` | `{"ok":true,"files":[...]}` / `{"ok":true,"patch":"..."}` |
| `storage.get` / `storage.set` | `{"scope":"workspace"\|"global","key":"k","value":...}` | `{"ok":true,"value":...}` |
| `config.get` | `{"key":"api_base"}` (reads `[plugins.<id>]` in `config.toml`) | `{"ok":true,"value":...}` |
| `net.fetch` | `{"url":"https://api.github.com/...","method":"GET","headers":{},"body":"","timeout_ms":10000}` | `{"ok":true,"status":200,"headers":{},"body":"..."}` |
| `ui.notify` | `{"key":"k","title":"...","body":"...","level":"info","buttons":[{"id":"ok","label":"OK"}]}` | `{"ok":true}` |
| `ui.open_form` / `ui.open_panel` / `ui.refresh_view` | `{"path":"pages/settings.html"}` / `{"id":"main"}` | `{"ok":true}` |
| `terminal.propose` | `{"command":"cargo test","cwd":"."}` | `{"ok":true,"queued":true}` |

## Declarative `ViewNode` widgets (`tiny_view` JSON)

Supported `kind` objects:
- `{"kind":"heading","text":"..."}` and `{"kind":"markdown","text":"..."}`
- `{"kind":"row","label":"...","detail":"...","badge":"...","action":{"command":"run"}}`
- `{"kind":"button","id":"sync","label":"Sync","primary":true}`
- `{"kind":"toggle","id":"watch","label":"Auto-check","value":true}`
- `{"kind":"input","id":"filter","placeholder":"Filter...","value":""}`
- `{"kind":"select","id":"mode","options":["fast","strict"],"value":"fast"}`
- `{"kind":"code","language":"rs","text":"fn main() {}"}`

## Sandboxed local HTML forms (`pages/*.html`)

Forms open in `WebTab` with `Content-Security-Policy: default-src 'none'; style-src 'unsafe-inline'; img-src data:; form-action tinyplugin:`. Submit data via `<form action="tinyplugin://submit" method="get">`; the host intercepts navigation and delivers `ui:form-submitted` (`{"form":"pages/settings.html","fields":{...}}`) to `tiny_event`.
