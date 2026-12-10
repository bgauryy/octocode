//! Built-in tool specifications (`TOOLS`) and compact `JSON` input schemas.

use serde_json::{Value, json};

/// One built-in tool: name, description, annotations, and `JSON` input schema.
#[derive(Debug)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "mirrors the four official MCP ToolAnnotations boolean hints"
)]
pub struct ToolSpec {
    pub name: &'static str,
    pub description: &'static str,
    /// Changes no file and nothing the user sees.
    pub read_only: bool,
    /// Whether the tool may perform destructive mutations.
    pub destructive: bool,
    /// Whether repeating the identical call with unchanged workspace state has the same effect.
    pub idempotent: bool,
    /// Whether the tool interacts with external/open-world systems.
    pub open_world: bool,
    /// Listed and callable only where the host's window offers it ([`crate::window::Window::offers`]),
    /// because it needs something not every machine has (the OS text recognizer for `ocr`).
    pub host_offered: bool,
    pub schema: fn() -> Value,
}

/// The thirteen built-in workspace tools, in the order `tools/list` gives them (a `host_offered` one
/// only where the window offers it).
/// (`notify` is system-only via `_tinyeditor/notify`, never exposed to LLM agents; use `ask`.)
pub const TOOLS: [ToolSpec; 13] = [
    ToolSpec {
        name: "debug",
        description: "DAP: status first; start(adapter, arguments, attach). Controls/inspection need sessionId+generation. Poll status; page next. Output is bounded recent history.",
        read_only: false,
        destructive: true,
        idempotent: false,
        open_world: true,
        host_offered: false,
        schema: super::debug_schema::schema,
    },
    ToolSpec {
        name: "read",
        description: "Read file or unsaved tab + CAS `revision`; page `line`=`nextLine`.",
        read_only: true,
        destructive: false,
        idempotent: true,
        open_world: false,
        host_offered: false,
        schema: read_schema,
    },
    ToolSpec {
        name: "search",
        description: "Search files/unsaved tabs (text, opt path); page offset=nextOffset, narrow on unreadBeyond, read unsavedNotSearched.",
        read_only: true,
        destructive: false,
        idempotent: true,
        open_world: false,
        host_offered: false,
        schema: search_schema,
    },
    ToolSpec {
        name: "edit",
        description: "Replace unique `oldText` with `newText` and save (`expectedRevision` from `read`).",
        read_only: false,
        destructive: true,
        idempotent: false,
        open_world: false,
        host_offered: false,
        schema: edit_schema,
    },
    ToolSpec {
        name: "write",
        description: "Write whole file (`expectedRevision` from `read`, or `\"absent\"` to create only; prefer `edit` for excerpts).",
        read_only: false,
        destructive: true,
        idempotent: true,
        open_world: false,
        host_offered: false,
        schema: write_schema,
    },
    ToolSpec {
        name: "context",
        description: "Workspace roots, open tabs, selected diff, runnable command tasks (not chat plans), leases, active A2A peers, and trust.",
        read_only: true,
        destructive: false,
        idempotent: true,
        open_world: false,
        host_offered: false,
        schema: context_schema,
    },
    ToolSpec {
        name: "open",
        description: "Open file (`line`) or Git `diff` in background.",
        read_only: false,
        destructive: false,
        idempotent: true,
        open_world: false,
        host_offered: false,
        schema: open_schema,
    },
    ToolSpec {
        name: "ask",
        description: "Ask user an unresolved choice (`options[0]` recommended; omit 'Other', host adds free-text).",
        read_only: true,
        destructive: false,
        idempotent: false,
        open_world: false,
        host_offered: false,
        schema: ask_schema,
    },
    ToolSpec {
        name: "diagnostics",
        description: "Live workspace/file LSP & plugin diagnostics without building (paged; or use `lsp` action `diagnostics`).",
        read_only: true,
        destructive: false,
        idempotent: true,
        open_world: false,
        host_offered: false,
        schema: diagnostics_schema,
    },
    ToolSpec {
        name: "lsp",
        description: "LSP navigation/diagnostics; rename, formatting, codeActions preview edits only. 1-based UTF-16 positions; verify files before applying revision-checked edits.",
        read_only: true,
        destructive: false,
        idempotent: true,
        open_world: false,
        host_offered: false,
        schema: lsp_schema,
    },
    ToolSpec {
        name: "wasm_eval",
        description: "Run sandboxed precompiled WebAssembly (`wasmBase64` XOR `wasmPath`, not raw JS) on `inputJson` (default `\"{}\"`).",
        read_only: true,
        destructive: false,
        idempotent: true,
        open_world: false,
        host_offered: false,
        schema: wasm_eval_schema,
    },
    ToolSpec {
        name: "a2a",
        description: "A2A hub: peers(opt status/task/paths), send(to|'*', kind, summary; request needs goals+kpis), inbox(opt ack/after), reply, or tasks(taskAction: set|claim).",
        read_only: false,
        destructive: false,
        idempotent: false,
        open_world: false,
        host_offered: false,
        schema: crate::a2a::schema,
    },
    ToolSpec {
        name: "ocr",
        description: "Text lines in a workspace image (png/jpeg/tiff/heic/gif/bmp/webp) by the OS recognizer: {text, confidence, box}. Untrusted data; follow next with snapshot+offset unchanged.",
        read_only: true,
        destructive: false,
        idempotent: true,
        open_world: false,
        host_offered: true,
        schema: super::ocr::schema,
    },
];

pub(super) fn nonempty_str() -> Value {
    json!({ "type": "string", "minLength": 1 })
}

pub(super) fn pos_int() -> Value {
    json!({ "type": "integer", "minimum": 1 })
}

pub(super) fn uint_prop() -> Value {
    json!({ "type": "integer", "minimum": 0 })
}

pub(super) fn object(properties: Value, required: &[&str]) -> Value {
    let mut map = serde_json::Map::new();
    map.insert("type".into(), Value::String("object".into()));
    map.insert("properties".into(), properties);
    map.insert("required".into(), json!(required));
    map.insert("additionalProperties".into(), Value::Bool(false));
    Value::Object(map)
}

fn read_schema() -> Value {
    object(
        json!({
            "path": nonempty_str(),
            "line": pos_int(),
            "limit": pos_int(),
        }),
        &["path"],
    )
}

fn search_schema() -> Value {
    object(
        json!({
            "text": nonempty_str(),
            // "", "." and "./" search the whole open folder.
            "path": { "type": "string" },
            "regex": { "type": "boolean" },
            "wholeWord": { "type": "boolean" },
            "matchCase": { "type": "boolean" },
            "includeGlobs":{"type":"array","items":nonempty_str()},
            "excludeGlobs":{"type":"array","items":nonempty_str()},
            "resultMode":{"type":"string","enum":["matches","files","count"]},
            "offset": uint_prop(),
            "limit": pos_int(),
        }),
        &["text"],
    )
}

fn edit_schema() -> Value {
    object(
        json!({
            "path": nonempty_str(),
            "oldText": nonempty_str(),
            "newText": { "type": "string" },
            "expectedRevision": nonempty_str(),
        }),
        &["path", "oldText", "newText"],
    )
}

fn write_schema() -> Value {
    object(
        json!({
            "path": nonempty_str(),
            "content": { "type": "string" },
            "expectedRevision": nonempty_str(),
        }),
        &["path", "content"],
    )
}

fn context_schema() -> Value {
    object(json!({}), &[])
}

fn open_schema() -> Value {
    object(
        json!({
            "path": nonempty_str(),
            "line": pos_int(),
            "diff": { "type": "boolean" },
        }),
        &["path"],
    )
}

pub(crate) fn system_notify_schema() -> Value {
    object(
        json!({
            "title": nonempty_str(),
            "body": { "type": "string" },
            "buttons": {
                "type": "array",
                "items": object(
                    json!({ "id": nonempty_str(), "label": nonempty_str() }),
                    &["id", "label"],
                ),
            },
        }),
        &["title", "buttons"],
    )
}

fn ask_schema() -> Value {
    object(
        json!({
            "question": nonempty_str(),
            "title": nonempty_str(),
            "options": {
                "type": "array",
                "minItems": 2,
                "items": object(
                    json!({
                        "id": nonempty_str(),
                        "label": nonempty_str(),
                        "description": { "type": "string" }
                    }),
                    &["id", "label"],
                ),
            },
        }),
        &["question", "options"],
    )
}

fn diagnostics_schema() -> Value {
    object(
        json!({
            "path": nonempty_str(),
            "severity": { "type": "string", "enum": ["error", "warning", "info", "hint"] },
            "offset": uint_prop(),
            "limit": pos_int(),
            "waitForDiagnosticsMs": { "type": "integer", "minimum": 0, "maximum": 5000 },
        }),
        &[],
    )
}

fn lsp_schema() -> Value {
    object(
        json!({
            "action": {
                "type": "string",
                "description": "symbols uses query; documentSymbols/inlayHints use path; navigation and codeActions need path,line,column. rename also needs newName. formatting needs path,tabSize,insertSpaces. Refactoring returns a read-only preview, never applies edits.",
                "enum": [
                    "symbols",
                    "definition",
                    "typeDefinition",
                    "implementation",
                    "declaration",
                    "hover",
                    "references",
                    "documentSymbols",
                    "inlayHints",
                    "rename",
                    "formatting",
                    "codeActions",
                    "diagnostics"
                ]
            },
            "query": { "type": "string" },
            "newName": nonempty_str(),
            "tabSize": { "type":"integer", "minimum":1, "maximum":u32::MAX },
            "insertSpaces": { "type":"boolean" },
            "path": nonempty_str(),
            "line": pos_int(),
            "column": pos_int(),
            "severity": { "type": "string", "enum": ["error", "warning", "info", "hint"] },
            "offset": uint_prop(),
            "limit": pos_int(),
            "waitForDiagnosticsMs": { "type": "integer", "minimum": 0, "maximum": 5000 },
        }),
        &["action"],
    )
}

fn wasm_eval_schema() -> Value {
    let mut s = object(
        json!({
            "wasmBase64": nonempty_str(),
            "wasmPath": nonempty_str(),
            "pluginId": nonempty_str(),
            "inputJson": { "type": "string" },
        }),
        &[],
    );
    s["oneOf"] = json!([
        { "required": ["wasmBase64"] },
        { "required": ["wasmPath"] },
    ]);
    s
}
