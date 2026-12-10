# Host-call API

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
| `editor.set_diagnostics` | `diagnostics` | `{"path":"src/lib.rs","diagnostics":[{"line":3,"column":1,"end_line":3,"end_column":8,"severity":"warning","message":"..."}]}` | `{"ok":true}` |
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
| `terminal.propose` | `terminal` | `{"command":"cargo test"}` | Proposal acknowledged; not execution |


Use explicit `scope = "workspace"` for project state; the default is `global`. Diagnostics use 1-based positions. Edits change the open buffer, not the disk; character offsets are not UTF-8 byte offsets. Pass the revision from `editor.read` to prevent overwriting intervening edits.

Headless hosts support workspace/Git/storage/config/network operations. UI-dependent calls refuse or return unavailable; `terminal.propose` can acknowledge without doing anything. No `fs.write`, process-spawn or config-set API exists. Check envelope `ok` and HTTP `data.ok`; networking also requires an allowed host, with 1 MiB request and 4 MiB response limits.
