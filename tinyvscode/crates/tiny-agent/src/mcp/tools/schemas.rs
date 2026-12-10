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
    pub schema: fn() -> Value,
}

/// The twelve built-in workspace tools, in the order `tools/list` gives them.
/// (`notify` is system-only via `_tinyeditor/notify`, never exposed to LLM agents; use `ask`.)
pub const TOOLS: [ToolSpec; 12] = [
    ToolSpec {
        name: "debug",
        description: "DAP: status first; start(adapter, arguments, attach). Controls/inspection need sessionId+generation. Poll status; page next. Output is bounded recent history.",
        read_only: false,
        destructive: true,
        idempotent: false,
        open_world: true,
        schema: super::debug_schema::schema,
    },
    ToolSpec {
        name: "read",
        description: "Read file or unsaved tab + CAS `revision`; page `line`=`nextLine`.",
        read_only: true,
        destructive: false,
        idempotent: true,
        open_world: false,
        schema: read_schema,
    },
    ToolSpec {
        name: "search",
        description: "Search files/unsaved tabs (text, opt path); page offset=nextOffset, narrow on unreadBeyond, read unsavedNotSearched.",
        read_only: true,
        destructive: false,
        idempotent: true,
        open_world: false,
        schema: search_schema,
    },
    ToolSpec {
        name: "edit",
        description: "Replace unique `oldText` with `newText` and save (`expectedRevision` from `read`).",
        read_only: false,
        destructive: true,
        idempotent: false,
        open_world: false,
        schema: edit_schema,
    },
    ToolSpec {
        name: "write",
        description: "Write whole file (`expectedRevision` from `read`, or `\"absent\"` to create only; prefer `edit` for excerpts).",
        read_only: false,
        destructive: true,
        idempotent: true,
        open_world: false,
        schema: write_schema,
    },
    ToolSpec {
        name: "context",
        description: "Workspace roots, open tabs, selected diff, tasks, leases, active A2A peers, and trust.",
        read_only: true,
        destructive: false,
        idempotent: true,
        open_world: false,
        schema: context_schema,
    },
    ToolSpec {
        name: "open",
        description: "Open file (`line`) or Git `diff` in background.",
        read_only: false,
        destructive: false,
        idempotent: true,
        open_world: false,
        schema: open_schema,
    },
    ToolSpec {
        name: "ask",
        description: "Ask user an unresolved choice (`options[0]` recommended; omit 'Other', host adds free-text).",
        read_only: true,
        destructive: false,
        idempotent: false,
        open_world: false,
        schema: ask_schema,
    },
    ToolSpec {
        name: "diagnostics",
        description: "Live workspace/file LSP & plugin diagnostics without building (paged; or use `lsp` action `diagnostics`).",
        read_only: true,
        destructive: false,
        idempotent: true,
        open_world: false,
        schema: diagnostics_schema,
    },
    ToolSpec {
        name: "lsp",
        description: "LSP: symbols(query), documentSymbols/inlayHints(path), diagnostics, or definition/typeDefinition/implementation/declaration/hover/references(1-based pos).",
        read_only: true,
        destructive: false,
        idempotent: true,
        open_world: false,
        schema: lsp_schema,
    },
    ToolSpec {
        name: "wasm_eval",
        description: "Run sandboxed precompiled WebAssembly (`wasmBase64` XOR `wasmPath`, not raw JS) on `inputJson` (default `\"{}\"`).",
        read_only: true,
        destructive: false,
        idempotent: true,
        open_world: false,
        schema: wasm_eval_schema,
    },
    ToolSpec {
        name: "a2a",
        description: "A2A hub: peers(opt status/task/paths), send(to|'*', kind, summary; request needs goals+kpis), inbox(opt ack/after), reply, or tasks(taskAction: set|claim).",
        read_only: false,
        destructive: false,
        idempotent: false,
        open_world: false,
        schema: crate::a2a::schema,
    },
];

fn nonempty_str() -> Value {
    json!({ "type": "string", "minLength": 1 })
}

fn pos_int() -> Value {
    json!({ "type": "integer", "minimum": 1 })
}

fn uint_prop() -> Value {
    json!({ "type": "integer", "minimum": 0 })
}

fn object(properties: Value, required: &[&str]) -> Value {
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
                    "diagnostics"
                ]
            },
            "query": { "type": "string" },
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
