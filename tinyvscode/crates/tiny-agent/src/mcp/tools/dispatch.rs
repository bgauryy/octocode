//! Argument parsing and built-in tool dispatch for [`crate::tools`].

use std::collections::HashSet;

use anyhow::{Result, bail};
use serde_json::{Map, Value, json};

use super::{json_content, text_content};
use crate::paths::normalize_relative;
use crate::search::Pages;
use crate::window::{
    AskChoice, AskOutcome, AskPrompt, Button, CANCELLED, CUSTOM_OPTION_ID, CallContext, DISMISSED,
    DiagnosticsQuery, Edit, LspAction, LspQuery, Notice, SearchQuery, WasmEvalQuery, Window,
};

struct Args(Map<String, Value>);

impl Args {
    fn string(&self, key: &str) -> String {
        self.opt_string(key).unwrap_or_default()
    }

    fn opt_string(&self, key: &str) -> Option<String> {
        self.0.get(key).and_then(Value::as_str).map(str::to_owned)
    }

    fn flag(&self, key: &str) -> bool {
        self.0.get(key).and_then(Value::as_bool).unwrap_or(false)
    }

    fn number(&self, key: &str) -> Option<usize> {
        self.0
            .get(key)
            .and_then(Value::as_u64)
            .map(|n| usize::try_from(n).unwrap_or(usize::MAX))
    }

    fn u64_val(&self, key: &str) -> Option<u64> {
        self.0.get(key).and_then(Value::as_u64)
    }
}

fn checked_path(args: &Args, key: &str) -> Result<String> {
    let path = normalize_relative(&args.string(key))?;
    if path.is_empty() {
        anyhow::bail!("`{key}` names the open folder itself; give a file inside it");
    }
    Ok(path)
}

fn checked_opt_path(args: &Args, key: &str) -> Result<Option<String>> {
    match args.opt_string(key) {
        // `.`, `./` and "" mean the whole open folder.
        Some(p) => Ok(Some(normalize_relative(&p)?).filter(|p| !p.is_empty())),
        None => Ok(None),
    }
}

pub(super) fn run(
    window: &mut impl Window,
    pages: &mut Pages,
    call: &CallContext,
    map: &Map<String, Value>,
) -> Result<Vec<Value>> {
    let args = Args(map.clone());
    Ok(match call.tool {
        "read" => run_read(window, call, &args)?,
        "search" => {
            let query = SearchQuery {
                text: args.string("text"),
                path: checked_opt_path(&args, "path")?,
                regex: args.flag("regex"),
                whole_word: args.flag("wholeWord"),
                match_case: args.flag("matchCase"),
            };
            vec![json_content(&pages.page(
                window,
                call,
                query,
                args.number("offset"),
                args.number("limit"),
            )?)]
        }
        "edit" => {
            let path = checked_path(&args, "path")?;
            let edit = Edit {
                old_text: args.string("oldText"),
                new_text: args.string("newText"),
                expected_revision: args.opt_string("expectedRevision"),
            };
            vec![text_content(&done(
                "Edited",
                &path,
                &window.edit(call, &path, &edit)?,
            ))]
        }
        "write" => {
            let path = checked_path(&args, "path")?;
            let expected = args.opt_string("expectedRevision");
            vec![text_content(&done(
                "Wrote",
                &path,
                &window.write(call, &path, &args.string("content"), expected.as_deref())?,
            ))]
        }
        "debug" => vec![json_content(
            &window.debug(call, &Value::Object(map.clone()))?,
        )],
        "context" => vec![json_content(&window.context(call)?)],
        "open" => {
            let path = checked_path(&args, "path")?;
            vec![text_content(&done(
                "Opened",
                &path,
                &window.open(call, &path, args.number("line"), args.flag("diff"))?,
            ))]
        }
        "ask" => run_ask(window, call, map)?,
        "diagnostics" => {
            let query = parse_diagnostics_query(&args)?;
            vec![json_content(&window.diagnostics(call, &query)?)]
        }
        "lsp" => {
            if args.string("action") == "diagnostics" {
                let query = parse_diagnostics_query(&args)?;
                vec![json_content(&window.diagnostics(call, &query)?)]
            } else {
                let query = parse_lsp_query(&args)?;
                vec![json_content(&window.lsp(call, &query)?)]
            }
        }
        "wasm_eval" => {
            let query = parse_wasm_eval_query(&args)?;
            vec![json_content(&window.wasm_eval(call, &query)?)]
        }
        "a2a" => vec![json_content(&window.a2a(call, map)?)],
        other => bail!("tool `{other}` has no handler"),
    })
}

fn run_read(window: &mut impl Window, call: &CallContext, args: &Args) -> Result<Vec<Value>> {
    let path = checked_path(args, "path")?;
    let (line, limit) = (args.number("line"), args.number("limit"));
    let result = window.read(call, &path, line, limit)?;
    let start = line.unwrap_or(1);
    let count = result.text.split_inclusive('\n').count();
    let mut head = json!({
        "path": path, "line": start, "lines": count,
        "totalLines": result.total_lines, "unsaved": result.unsaved,
        "revision": result.revision,
    });
    if count > 0 && start.saturating_add(count) <= result.total_lines {
        head["nextLine"] = json!(start + count);
    }
    Ok(vec![json_content(&head), text_content(&result.text)])
}

pub(super) fn run_notify(
    window: &mut impl Window,
    call: &CallContext,
    map: &Map<String, Value>,
) -> Result<Vec<Value>> {
    let notice = parse_notice(map)?;
    let button = match window.notify(call, &notice)? {
        None => DISMISSED.to_owned(),
        Some(id) if notice.buttons.iter().any(|b| b.id == id) => id,
        Some(id) => {
            bail!("the window answered with `{id}`, which is not one of the buttons")
        }
    };
    Ok(vec![json_content(&json!({ "button": button }))])
}

fn parse_diagnostics_query(args: &Args) -> Result<DiagnosticsQuery> {
    let wait_for_diagnostics_ms = args.u64_val("waitForDiagnosticsMs").unwrap_or(0).min(5_000);
    Ok(DiagnosticsQuery {
        path: checked_opt_path(args, "path")?,
        severity: args.opt_string("severity"),
        offset: args.number("offset").unwrap_or(0),
        limit: args.number("limit").unwrap_or(100).clamp(1, 500),
        wait_for_diagnostics_ms,
    })
}

fn parse_lsp_query(args: &Args) -> Result<LspQuery> {
    let action = match args.string("action").as_str() {
        "symbols" => LspAction::Symbols,
        "definition" => LspAction::Definition,
        "typeDefinition" => LspAction::TypeDefinition,
        "implementation" => LspAction::Implementation,
        "declaration" => LspAction::Declaration,
        "hover" => LspAction::Hover,
        "references" => LspAction::References,
        "documentSymbols" => LspAction::DocumentSymbols,
        "inlayHints" => LspAction::InlayHints,
        other => bail!("unsupported `lsp` action `{other}`"),
    };
    let path = checked_opt_path(args, "path")?;
    let line = args.number("line");
    let column = args.number("column");
    if matches!(
        action,
        LspAction::Definition
            | LspAction::TypeDefinition
            | LspAction::Implementation
            | LspAction::Declaration
            | LspAction::Hover
            | LspAction::References
    ) && (path.is_none() || line.is_none_or(|n| n < 1) || column.is_none_or(|n| n < 1))
    {
        bail!(
            "`lsp` action `{}` requires `path`, `line`, and `column`",
            args.string("action")
        );
    }
    if matches!(action, LspAction::DocumentSymbols | LspAction::InlayHints) && path.is_none() {
        bail!("`lsp` action `{}` requires `path`", args.string("action"));
    }
    Ok(LspQuery {
        action,
        query: args.opt_string("query"),
        path,
        line,
        column,
        limit: args.number("limit").unwrap_or(100).clamp(1, 500),
    })
}

fn parse_wasm_eval_query(args: &Args) -> Result<WasmEvalQuery> {
    let wasm_base64 = args.opt_string("wasmBase64");
    let wasm_path = checked_opt_path(args, "wasmPath")?;
    match (&wasm_base64, &wasm_path) {
        (Some(_), Some(_)) => {
            bail!("`wasm_eval` accepts either `wasmBase64` or `wasmPath`, not both")
        }
        (None, None) => bail!("`wasm_eval` requires either `wasmBase64` or `wasmPath`"),
        _ => {}
    }
    let input_json = args
        .opt_string("inputJson")
        .unwrap_or_else(|| "{}".to_owned());
    Ok(WasmEvalQuery {
        wasm_base64,
        wasm_path,
        input_json,
    })
}

fn done(verb: &str, path: &str, note: &str) -> String {
    if note.is_empty() {
        format!("{verb} {path}.")
    } else {
        format!("{verb} {path}. {note}")
    }
}

fn parse_notice(map: &Map<String, Value>) -> Result<Notice> {
    let args = Args(map.clone());
    let mut seen = HashSet::new();
    let mut buttons = Vec::new();
    for button in map
        .get("buttons")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
    {
        let field = |key| {
            button
                .get(key)
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_owned()
        };
        let (id, label) = (field("id"), field("label"));
        if id == DISMISSED {
            bail!(
                "a button id must not be `{DISMISSED}`, which means the user closed the notification"
            );
        }
        if !seen.insert(id.clone()) {
            bail!("button id `{id}` is given twice");
        }
        buttons.push(Button { id, label });
    }
    Ok(Notice {
        title: args.string("title"),
        body: args.opt_string("body"),
        buttons,
    })
}

fn run_ask(
    window: &mut impl Window,
    call: &CallContext,
    map: &Map<String, Value>,
) -> Result<Vec<Value>> {
    let prompt = parse_ask_prompt(map)?;
    let payload = match window.ask(call, &prompt)? {
        AskOutcome::Answered { id, label } => {
            json!({ "status": "answered", "selectedId": id, "selectedLabel": label })
        }
        AskOutcome::Custom { text } => {
            json!({ "status": "answered", "selectedId": "custom", "selectedLabel": text, "customText": text })
        }
        AskOutcome::Cancelled => json!({
            "status": CANCELLED,
            "selectedId": Value::Null,
            "note": "The user dismissed the question without selecting an option."
        }),
    };
    Ok(vec![json_content(&payload)])
}

pub(crate) fn parse_ask_prompt(map: &Map<String, Value>) -> Result<AskPrompt> {
    let args = Args(map.clone());
    let question = args.string("question");
    if question.trim().is_empty() || question.contains('\0') {
        bail!("`question` must contain non-empty text");
    }
    let title = args.opt_string("title");
    if let Some(t) = &title
        && (t.trim().is_empty() || t.chars().any(char::is_control))
    {
        bail!("`title` must be a non-empty single-line string");
    }
    let raw_options = map
        .get("options")
        .and_then(Value::as_array)
        .ok_or_else(|| anyhow::anyhow!("`options` must be an array"))?;
    if raw_options.len() < 2 {
        bail!("`options` must contain at least 2 choices");
    }
    let mut seen = HashSet::new();
    let mut options = Vec::with_capacity(raw_options.len());
    for opt in raw_options {
        let id = opt
            .get("id")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .trim()
            .to_owned();
        let label = opt
            .get("label")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .trim()
            .to_owned();
        if id.is_empty() || label.is_empty() {
            bail!("each option requires non-empty `id` and `label`");
        }
        if id.chars().any(char::is_control) || label.chars().any(char::is_control) {
            bail!("option `id` and `label` cannot contain control characters");
        }
        if matches!(
            id.as_str(),
            DISMISSED | CANCELLED | CUSTOM_OPTION_ID | "custom"
        ) {
            bail!("option id `{id}` is reserved for cancelled/custom prompts");
        }
        if !seen.insert(id.clone()) {
            bail!("option id `{id}` is given twice");
        }
        let description = opt
            .get("description")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty() && !s.contains('\0'))
            .map(str::to_owned);
        options.push(AskChoice {
            id,
            label,
            description,
        });
    }
    Ok(AskPrompt {
        title,
        question,
        options,
    })
}
