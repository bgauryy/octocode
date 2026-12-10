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
  - Commands need `tiny_run` or `tiny_event`; agent tools need `tiny_agent_tool` or `tiny_event`; subscriptions need `tiny_event`. Each takes `(i32, i32, i32, i32) -> i64`. View-only guests need no event export unless they subscribe to widget events.

## `ViewNode` widgets and HTML forms

`tiny_view` returns a JSON array of `ViewNode` objects:
- `{"kind":"heading","text":"..."}` · `{"kind":"markdown","text":"..."}` · `{"kind":"code","language":"rs","text":"..."}`
- `{"kind":"badge","label":"ok","tone":"neutral"|"info"|"ok"|"warn"|"error"}`
- `{"kind":"row","label":"...","detail":"...","badge":"...","action":{"command":"run"}}` or `{"action":{"open":"src/lib.rs","line":12}}`
- `{"kind":"button","id":"sync","label":"Sync","primary":true}` · `{"kind":"toggle","id":"watch","label":"Auto-check","value":true}`
- `{"kind":"input","id":"filter","placeholder":"Filter...","value":""}` · `{"kind":"select","id":"mode","options":["fast","strict"],"value":"fast"}`

Local forms (`pages/*.html`) run under `Content-Security-Policy: default-src 'none'; style-src 'unsafe-inline'; img-src data:; form-action tinyplugin:`. Submitting `<form action="tinyplugin://submit" method="get">` sends `ui:form-submitted` (`{"form":"submit","values":{...}}`) to `tiny_event`.

Command fallback: `tiny_event("command:run", {"command":"id","context":"..."})`. Agent fallback: `tiny_event("agent:tool", {"name":"tool","arguments":{...}})`. Dedicated `tiny_run` / `tiny_agent_tool` exports take precedence and receive two strings.
