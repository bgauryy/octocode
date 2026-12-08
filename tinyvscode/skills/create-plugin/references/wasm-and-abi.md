Load when implementing `src/lib.rs` (`wasm32-unknown-unknown`), calling `tiny.call`, building `ViewNode` JSON, or writing `pages/*.html` forms.

# WebAssembly ABI, UI nodes, and local forms

Compile plugins to `wasm32-unknown-unknown` without WASI (`opt-level = "s"`, `lto = true`, `strip = true`, `panic = "abort"`), capped at `64 MiB` memory (`1` memory, `1` instance) and `200,000,000` fuel per call. Strings cross the boundary as `(ptr << 32) | len` (`i64`) allocated with `tiny_alloc(len: i32) -> i32`. Only `packed == -1` (`0xffff_ffff_ffff_ffff`) marks failure; other negative `i64` values carry valid pointers above `2 GiB`.

Buffer rules:
- **Inputs and host returns:** Host allocates argument and `tiny.call` result buffers with `tiny_alloc(len)`; guest code owns and frees them (`Box::from_raw`).
- **Replies:** Export return values point to a reusable guest reply buffer (`<= 4 MiB`) valid until the next export call; do not leak buffers per call.

## Exports and imports (`manifest_version = 1`)

- **Host imports (`#[link(wasm_import_module = "tiny")]`):**
  - `fn call(op_ptr: *const u8, op_len: usize, json_ptr: *const u8, json_len: usize) -> i64`
  - `fn log(ptr: *const u8, len: usize)` (optional)
- **Required exports (checked by `tinyeditor --plugin check` and `plugin-tool.mjs validate`):**
  - `memory` and `tiny_alloc(len: i32) -> i32`
  - `tiny_view(id_ptr: i32, id_len: i32) -> i64` when `[[view]]` or `[[status]]` is declared
  - `tiny_event(kind_ptr: i32, kind_len: i32, json_ptr: i32, json_len: i32) -> i64` (optional `tiny_run` and `tiny_agent_tool` with `(i32, i32, i32, i32) -> i64` take precedence when exported)

## `tiny.call(op, req_json)` operations

Envelopes: `{"ok":true,"data":{...}}`, `{"ok":true}`, or `{"ok":false,"error":{"code":"...","message":"..."}}`.

| `op` | Permission | Request JSON | Success JSON |
|---|---|---|---|
| `log` | *(none)* | `{"message":"..."}` | `{"ok":true}` |
| `config.get` | *(none)* | `{"key":"api_base"}` | `{"ok":true,"data":{"value":"..."\|null}}` |
| `fs.read` | `read:workspace` | `{"path":"src/lib.rs"}` (`<= 4 MiB`) | `{"ok":true,"data":{"path":"...","text":"..."}}` |
| `fs.list` | `read:workspace` | `{"prefix":"src/","after":"src/a.rs","limit":5000}` (optional; follow `next_after` while `truncated == true`) | `{"ok":true,"data":{"files":[...],"truncated":false,"next_after":null,"total_matched":12}}` |
| `editor.active` / `editor.selection` | `read:workspace` | `{}` | `{"ok":true,"data":{"path":"...","language":"rust","dirty":false,"revision":7,"cursor":0}}` |
| `editor.read` | `read:workspace` | `{"path":"src/lib.rs"}` (`<= 4 MiB`, open tab or disk) | `{"ok":true,"data":{"path":"...","text":"...","dirty":false,"revision":7}}` |
| `editor.open` | `write:editor` | `{"path":"src/lib.rs","line":10}` | `{"ok":true}` |
| `editor.apply_edit` | `write:editor` | `{"path":"src/lib.rs","expected_revision":7,"start_char":0,"end_char":4,"replacement":"pub "}` (omit both `start_char`/`end_char` only to replace whole buffer) | `{"ok":true,"data":{"revision":8}}` |
| `editor.set_diagnostics` | `diagnostics` | `{"path":"src/lib.rs","diagnostics":[{"line":3,"col":0,"end_line":3,"end_col":8,"severity":"warning","message":"..."}]}` | `{"ok":true}` |
| `editor.clear_diagnostics` | `diagnostics` | `{}` or `{"path":"src/lib.rs"}` | `{"ok":true}` |
| `git.status` | `read:workspace` | `{}` | `{"ok":true,"data":{"branch":"main","ahead":0,"behind":0,"staged":[...],"changed":[...]}}` |
| `git.diff` | `read:workspace` | `{"path":"src/lib.rs","staged":false}` | `{"ok":true,"data":{"path":"...","staged":false,"patch":"..."}}` |
| `storage.get` | `storage` | `{"scope":"workspace"\|"global","key":"k"}` | `{"ok":true,"data":{"value":"..."\|null}}` |
| `storage.set` | `storage` | `{"scope":"workspace"\|"global","key":"k","value":"..."}` | `{"ok":true}` |
| `storage.delete` | `storage` | `{"scope":"workspace"\|"global","key":"k"}` | `{"ok":true,"data":{"deleted":true}}` |
| `storage.list` | `storage` | `{"scope":"workspace"\|"global","prefix":""}` | `{"ok":true,"data":{"keys":["k"]}}` |
| `ui.notify` | `ui` | `{"key":"k","title":"...","body":"...","level":"info","buttons":[{"id":"fix","label":"Fix"}]}` | `{"ok":true}` |
| `ui.open_form` | `ui` | `{"path":"pages/settings.html","title":"Settings"}` | `{"ok":true}` |
| `ui.open_panel` / `ui.refresh_view` | `ui` | `{"view":"main"}` (or `{}` on `refresh_view`) | `{"ok":true}` |
| `net.fetch` | `net:http` | `{"url":"https://api.github.com/...","method":"GET","headers":{},"body":"","timeout_ms":10000}` | `{"ok":true,"data":{"status":200,"headers":{},"body":"..."}}` |
| `terminal.propose` | `terminal` | `{"command":"cargo test"}` | `{"ok":true}` |

## `ViewNode` widgets and HTML forms

`tiny_view` returns a JSON array of `ViewNode` objects:
- `{"kind":"heading","text":"..."}` · `{"kind":"markdown","text":"..."}` · `{"kind":"code","language":"rs","text":"..."}`
- `{"kind":"badge","label":"ok","tone":"neutral"|"info"|"ok"|"warn"|"error"}`
- `{"kind":"row","label":"...","detail":"...","badge":"...","action":{"command":"run"}}` or `{"action":{"open":"src/lib.rs","line":12}}`
- `{"kind":"button","id":"sync","label":"Sync","primary":true}` · `{"kind":"toggle","id":"watch","label":"Auto-check","value":true}`
- `{"kind":"input","id":"filter","placeholder":"Filter...","value":""}` · `{"kind":"select","id":"mode","options":["fast","strict"],"value":"fast"}`

Local forms (`pages/*.html`) run under `Content-Security-Policy: default-src 'none'; style-src 'unsafe-inline'; img-src data:; form-action tinyplugin:`. Submitting `<form action="tinyplugin://submit" method="get">` sends `ui:form-submitted` (`{"form":"submit","values":{...}}`) to `tiny_event`.
