//! Built-in tool specifications (`TOOLS`) and `JSON` Schema subset validator.

use serde_json::{Value, json};

/// One built-in tool: name, description, annotations, and `JSON` input schema.
#[derive(Debug)]
pub struct ToolSpec {
    pub name: &'static str,
    pub description: &'static str,
    /// Changes no file and nothing the user sees.
    pub read_only: bool,
    /// Whether the tool may perform destructive mutations.
    pub destructive: bool,
    /// Whether the tool interacts with external/open-world systems.
    pub open_world: bool,
    pub schema: fn() -> Value,
}

/// The ten built-in tools, in the order `tools/list` gives them.
pub const TOOLS: [ToolSpec; 10] = [
    ToolSpec {
        name: "read",
        description: "Read a file of the open folder as the editor holds it, unsaved text included, plus its \
                      `revision` token for compare-and-swap edits. Prefer it to reading the disk when the user may \
                      have the file open. `line` (1-based) and `limit` page long files: follow `nextLine`.",
        read_only: true,
        destructive: false,
        open_world: false,
        schema: read_schema,
    },
    ToolSpec {
        name: "search",
        description: "Search the open folder's files; open tabs are searched with their unsaved text. Paged: repeat the \
                      same query with `offset` = `nextOffset` until it is absent. `unreadBeyond` means the engine \
                      stopped at its limit: narrow `path` or the query. `unsavedNotSearched` lists files with unsaved edits \
                      in the window whose disk text was searched but not the unsaved text: `read` them.",
        read_only: true,
        destructive: false,
        open_world: false,
        schema: search_schema,
    },
    ToolSpec {
        name: "edit",
        description: "Replace the one occurrence of `oldText` with `newText` through the editor, so the user's unsaved \
                      text in that tab survives and the tab is saved. Pass `expectedRevision` from `read` to prevent \
                      stale overwrites. Fails, stating the count, unless `oldText` occurs exactly once.",
        read_only: false,
        destructive: true,
        open_world: false,
        schema: edit_schema,
    },
    ToolSpec {
        name: "write",
        description: "Create or replace a whole file through the editor, creating missing parent folders inside the \
                      open folder. Refuses to clobber an open tab with unsaved user edits unless `expectedRevision` \
                      matches the tab's current `revision`. Pass `absent` as expectedRevision for create-only. Prefer `edit` for partial changes.",
        read_only: false,
        destructive: true,
        open_world: false,
        schema: write_schema,
    },
    ToolSpec {
        name: "context",
        description: "What the user sees in the window: root folder(s), open tabs, the tab on show, the selected change \
                      and restricted mode. Call it to learn what the user is working on.",
        read_only: true,
        destructive: false,
        open_world: false,
        schema: context_schema,
    },
    ToolSpec {
        name: "open",
        description: "Show the user a file in the window, at `line`, or its diff with `diff: true`. Opens in the \
                      background without taking the keyboard.",
        read_only: false,
        destructive: false,
        open_world: false,
        schema: open_schema,
    },
    ToolSpec {
        name: "notify",
        description: "Ask the user something in the window: posts a notification with buttons and waits for the \
                      answer. Returns the chosen button's `id`, or `dismissed`.",
        read_only: false,
        destructive: false,
        open_world: false,
        schema: notify_schema,
    },
    ToolSpec {
        name: "diagnostics",
        description: "Read live language-server and plugin diagnostics in the open workspace without spawning a compiler. \
                      Optional `path`, `severity` (`error`, `warning`, `info`, `hint`), `waitForDiagnosticsMs` \
                      (`0..=5000`); paged with `offset` and `limit`.",
        read_only: true,
        destructive: false,
        open_world: false,
        schema: diagnostics_schema,
    },
    ToolSpec {
        name: "lsp",
        description: "Query workspace symbols (`action: \"symbols\"`, works even with zero LSP servers running) or \
                      headless language-server `definition`, `hover`, `references` (at 1-based `line` and `column`), \
                      and `documentSymbols` (`path`) without stealing focus.",
        read_only: true,
        destructive: false,
        open_world: false,
        schema: lsp_schema,
    },
    ToolSpec {
        name: "wasm_eval",
        description: "Evaluate a pure WebAssembly module (`wasmBase64` or workspace-relative `wasmPath`, mutually \
                      exclusive) with optional `inputJson` (default `{}`) in a fuel- and memory-bounded sandbox.",
        read_only: true,
        destructive: false,
        open_world: false,
        schema: wasm_eval_schema,
    },
];

fn path_property(what: &str) -> Value {
    json!({ "type": "string", "minLength": 1, "description": format!("{what}, relative to the open folder") })
}

fn line_property() -> Value {
    json!({ "type": "integer", "minimum": 1, "description": "1-based line" })
}

fn revision_property() -> Value {
    json!({
        "type": "string",
        "minLength": 1,
        "description": "Compare-and-swap `revision` token returned by `read`"
    })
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
            "path": path_property("File"),
            "line": line_property(),
            "limit": { "type": "integer", "minimum": 1, "description": "Lines to return (default: to the end)" },
        }),
        &["path"],
    )
}

fn search_schema() -> Value {
    object(
        json!({
            "text": { "type": "string", "minLength": 1, "description": "Text or, with `regex`, a regular expression" },
            "path": path_property("File or folder to search in (default: the whole folder)"),
            "regex": { "type": "boolean" },
            "wholeWord": { "type": "boolean" },
            "matchCase": { "type": "boolean" },
            "offset": { "type": "integer", "minimum": 0, "description": "From the previous page's `nextOffset`" },
            "limit": { "type": "integer", "minimum": 1, "description": "Matches per page" },
        }),
        &["text"],
    )
}

fn edit_schema() -> Value {
    object(
        json!({
            "path": path_property("File"),
            "oldText": { "type": "string", "minLength": 1, "description": "Exact text that occurs once in the file" },
            "newText": { "type": "string" },
            "expectedRevision": revision_property(),
        }),
        &["path", "oldText", "newText"],
    )
}

fn write_schema() -> Value {
    object(
        json!({
            "path": path_property("File"),
            "content": { "type": "string" },
            "expectedRevision": revision_property(),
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
            "path": path_property("File"),
            "line": line_property(),
            "diff": { "type": "boolean", "description": "Show the file's diff instead of its text" },
        }),
        &["path"],
    )
}

fn notify_schema() -> Value {
    object(
        json!({
            "title": { "type": "string", "minLength": 1 },
            "body": { "type": "string" },
            "buttons": {
                "type": "array",
                "items": object(
                    json!({ "id": { "type": "string", "minLength": 1 }, "label": { "type": "string", "minLength": 1 } }),
                    &["id", "label"],
                ),
            },
        }),
        &["title", "buttons"],
    )
}

fn diagnostics_schema() -> Value {
    object(
        json!({
            "path": path_property("Optional file filter"),
            "severity": {
                "type": "string",
                "enum": ["error", "warning", "info", "hint"],
                "description": "Minimum or exact diagnostic severity filter"
            },
            "offset": { "type": "integer", "minimum": 0 },
            "limit": { "type": "integer", "minimum": 1 },
            "waitForDiagnosticsMs": {
                "type": "integer",
                "minimum": 0,
                "maximum": 5000,
                "description": "Milliseconds (0..=5000) to wait for fresh LSP diagnostics before answering"
            },
        }),
        &[],
    )
}

fn lsp_schema() -> Value {
    object(
        json!({
            "action": {
                "type": "string",
                "enum": ["symbols", "definition", "hover", "references", "documentSymbols"],
                "description": "`symbols`, `definition`, `hover`, `references`, or `documentSymbols`"
            },
            "query": { "type": "string", "description": "Substring filter when `action` is `symbols`" },
            "path": path_property("Target file for `definition`, `hover`, `references`, or `documentSymbols`"),
            "line": line_property(),
            "column": { "type": "integer", "minimum": 1, "description": "1-based UTF-16 column" },
            "limit": { "type": "integer", "minimum": 1 },
        }),
        &["action"],
    )
}

fn wasm_eval_schema() -> Value {
    object(
        json!({
            "wasmBase64": {
                "type": "string",
                "minLength": 1,
                "description": "Base64-encoded WebAssembly binary (mutually exclusive with `wasmPath`)"
            },
            "wasmPath": path_property("Workspace-relative `.wasm` file (mutually exclusive with `wasmBase64`)"),
            "inputJson": {
                "type": "string",
                "description": "JSON input string passed to the module (default: `{}`)"
            },
        }),
        &[],
    )
}

/// Checks `value` against the subset of `JSON` Schema the tool table uses.
pub fn validate(schema: &Value, value: &Value, at: &str) -> Result<(), String> {
    let kind = schema.get("type").and_then(Value::as_str).unwrap_or("");
    let fits = match kind {
        "object" => value.is_object(),
        "string" => value.is_string(),
        "integer" => value.is_u64() || value.is_i64(),
        "number" => value.is_number(),
        "boolean" => value.is_boolean(),
        "array" => value.is_array(),
        _ => true,
    };
    if !fits {
        return Err(format!("{at} must be {}", article(kind)));
    }
    if let Some(allowed) = schema.get("enum").and_then(Value::as_array)
        && !allowed.contains(value)
    {
        let opts: Vec<&str> = allowed.iter().filter_map(Value::as_str).collect();
        return Err(format!("{at} must be one of: {}", opts.join(", ")));
    }
    if let Some(min) = schema.get("minLength").and_then(Value::as_u64)
        && value
            .as_str()
            .is_some_and(|s| (s.chars().count() as u64) < min)
    {
        return Err(format!("{at} must not be empty"));
    }
    if let Some(min) = schema.get("minimum").and_then(Value::as_i64)
        && value.as_i64().is_some_and(|n| n < min)
    {
        return Err(format!("{at} must be at least {min}"));
    }
    if let Some(max) = schema.get("maximum").and_then(Value::as_i64)
        && (value.as_i64().is_some_and(|n| n > max) || (value.as_i64().is_none() && value.is_u64()))
    {
        return Err(format!("{at} must be at most {max}"));
    }
    if let (Some(items), Some(array)) = (schema.get("items"), value.as_array()) {
        for (index, item) in array.iter().enumerate() {
            validate(items, item, &format!("{at}[{index}]"))?;
        }
    }
    if let Some(obj) = value.as_object() {
        let properties = schema.get("properties").and_then(Value::as_object);
        for key in schema
            .get("required")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
        {
            if !obj.contains_key(key) {
                return Err(format!("{at} needs `{key}`"));
            }
        }
        for (key, item) in obj {
            match properties.and_then(|p| p.get(key)) {
                Some(property) => validate(property, item, &format!("`{key}`"))?,
                None if schema.get("additionalProperties") == Some(&Value::Bool(false)) => {
                    let known: Vec<&str> = properties
                        .into_iter()
                        .flat_map(|p| p.keys())
                        .map(String::as_str)
                        .collect();
                    return Err(format!(
                        "{at} has unknown `{key}`; known: {}",
                        known.join(", ")
                    ));
                }
                None => {}
            }
        }
    }
    Ok(())
}

fn article(kind: &str) -> String {
    match kind {
        "object" | "array" | "integer" => format!("an {kind}"),
        _ => format!("a {kind}"),
    }
}
