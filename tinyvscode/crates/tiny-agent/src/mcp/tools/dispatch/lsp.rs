//! Validation of navigation and refactoring preview inputs.
use super::{Args, checked_opt_path};
use crate::window::{LspAction, LspQuery, Window};
use anyhow::{Result, bail};
use serde_json::Value;

pub(super) fn parse_lsp_query(window: &mut impl Window, args: &Args) -> Result<LspQuery> {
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
        "rename" => LspAction::Rename,
        "formatting" => LspAction::Formatting,
        "codeActions" => LspAction::CodeActions,
        other => bail!("unsupported `lsp` action `{other}`"),
    };
    let path = checked_opt_path(window, args, "path")?;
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
            | LspAction::Rename
            | LspAction::CodeActions
    ) && (path.is_none() || line.is_none_or(|n| n < 1) || column.is_none_or(|n| n < 1))
    {
        bail!(
            "`lsp` action `{}` requires `path`, `line`, and `column`",
            args.string("action")
        );
    }
    if matches!(
        action,
        LspAction::DocumentSymbols | LspAction::InlayHints | LspAction::Formatting
    ) && path.is_none()
    {
        bail!("`lsp` action `{}` requires `path`", args.string("action"));
    }
    let refactor = crate::window::RefactorQuery {
        new_name: args.opt_string("newName"),
        tab_size: args.u64_val("tabSize").and_then(|n| u32::try_from(n).ok()),
        insert_spaces: args.0.get("insertSpaces").and_then(Value::as_bool),
    };
    anyhow::ensure!(
        action != LspAction::Rename || refactor.new_name.is_some(),
        "rename requires `newName`"
    );
    anyhow::ensure!(
        action != LspAction::Formatting
            || (refactor.tab_size.is_some() && refactor.insert_spaces.is_some()),
        "formatting requires `tabSize` and `insertSpaces`"
    );
    Ok(LspQuery {
        action,
        refactor,
        query: args.opt_string("query"),
        path,
        line,
        column,
        limit: args.number("limit").unwrap_or(100).clamp(1, 500),
    })
}
