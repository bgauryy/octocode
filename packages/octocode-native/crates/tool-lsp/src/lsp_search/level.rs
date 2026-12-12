//! `lsp.level`: which rung of the resolution ladder answered a row, and the
//! install hint a row without a server carries.
//!
//! The ladder is IDE, server, syntax, text ([`super::ladder::run_page`]). A
//! rung that answers stamps its own level (the IDE and syntax rungs stamp
//! `ide` and `syntax`); every other row is stamped here, once, as it leaves the page:
//! a row whose server was available is a `server` row, and a row no engine
//! answered is a `text` row whose leads are all there is.
use octocode_contract_types::ErrorCode;
use serde_json::{Value, json};

/// The engine that answered (the contract's `lsp.level`).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum Level {
    Ide,
    Server,
    Syntax,
    Text,
}

impl Level {
    pub(super) fn name(self) -> &'static str {
        match self {
            Self::Ide => "ide",
            Self::Server => "server",
            Self::Syntax => "syntax",
            Self::Text => "text",
        }
    }
}

/// Stamp `row`'s `lsp.level` unless a rung already did. A row with no `lsp`
/// receipt (a stale-snapshot or saved-page restart) answered nothing and
/// gets none. A `text` row whose server did not start or was not found
/// names how to install it when the catalog knows and its error does not
/// already say.
pub(super) fn stamp(row: &mut Value) {
    let unavailable = row.get("errorCode") == Some(&json!(ErrorCode::ServerUnavailable));
    let error = row
        .get("error")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_owned();
    let Some(lsp) = row.get_mut("lsp").and_then(Value::as_object_mut) else {
        return;
    };
    if lsp.contains_key("level") {
        return;
    }
    let level = if lsp.get("serverAvailable").and_then(Value::as_bool) == Some(true) {
        Level::Server
    } else {
        Level::Text
    };
    lsp.insert("level".into(), json!(level.name()));
    let hint = (level == Level::Text && unavailable)
        .then(|| install_hint(lsp.get("receipt"), &error))
        .flatten();
    if let Some(hint) = hint {
        octocode_runtime_base::response::paging::push_warnings(row, [hint]);
    }
}

/// `lsp.source` of a hierarchy answer the server gave through its heritage
/// clauses' definitions: the supertypes of a server with no type hierarchy.
pub(super) const HERITAGE_ROUTE: &str = "heritage";
/// `lsp.source` of a hierarchy answer the server gave through
/// `textDocument/implementation`: the subtypes of such a server.
pub(super) const IMPLEMENTATION_ROUTE: &str = "implementation";
/// The `lsp.source` values of an answer the server itself verified by
/// another request: as sound as its own hierarchy, unlike a source scan.
const SERVER_ROUTES: [&str; 2] = [HERITAGE_ROUTE, IMPLEMENTATION_ROUTE];

/// Drop the `lsp` receipt of a row it only reassures about: the server
/// answered at the `server` level and reported no errors. The receipt
/// decides a next step only when it deviates (another level, an
/// unavailable server, an unverified `source`, diagnostics that are errors,
/// truncated or unavailable), so every such row keeps it whole; so does
/// every error row. A `source` that names the server's own route to the
/// answer ([`SERVER_ROUTES`]) is no deviation. The compilation context (C family) explains only a gap:
/// a row that is neither partial nor empty drops it first.
pub(super) fn omit_healthy_receipt(row: &mut Value) {
    let status = row.get("status").and_then(Value::as_str);
    let gap = row.get("isPartial").and_then(Value::as_bool) == Some(true)
        || matches!(status, Some("empty" | "error"));
    if !gap
        && let Some(context) = row
            .pointer_mut("/lsp/analysisContext")
            .and_then(Value::as_object_mut)
    {
        context.shift_remove("compilation");
        if context.is_empty()
            && let Some(lsp) = row.get_mut("lsp").and_then(Value::as_object_mut)
        {
            lsp.shift_remove("analysisContext");
        }
    }
    // An error row's `serverAvailable` says whether its server would launch.
    let healthy = row.get("status").and_then(Value::as_str) != Some("error")
        && row
            .get("lsp")
            .and_then(Value::as_object)
            .is_some_and(|lsp| {
                lsp.get("serverAvailable") == Some(&json!(true))
                    && lsp.get("level") == Some(&json!(Level::Server.name()))
                    && lsp.get("analysisContext").is_none_or(clean_analysis)
                    && lsp.get("source").is_none_or(|source| {
                        SERVER_ROUTES
                            .iter()
                            .any(|route| source.as_str() == Some(route))
                    })
                    && lsp.keys().all(|key| {
                        [
                            "serverAvailable",
                            "level",
                            "provider",
                            "source",
                            "analysisContext",
                        ]
                        .contains(&key.as_str())
                    })
            });
    if healthy && let Some(row) = row.as_object_mut() {
        row.shift_remove("lsp");
    }
    state_what_the_level_does_not(row);
}

/// A kept receipt states what the row's level and operation do not: never
/// the provider (the operation names it) nor `serverAvailable` (true for
/// `ide` and `server`, false for `syntax` and `text`), and the level only
/// when it is not `server`. A receipt left with nothing is dropped.
fn state_what_the_level_does_not(row: &mut Value) {
    let Some(fields) = row.as_object_mut() else {
        return;
    };
    let Some(lsp) = fields.get_mut("lsp").and_then(Value::as_object_mut) else {
        return;
    };
    lsp.shift_remove("provider");
    lsp.shift_remove("serverAvailable");
    if lsp.get("level") == Some(&json!(Level::Server.name())) {
        lsp.shift_remove("level");
    }
    if lsp.is_empty() {
        fields.shift_remove("lsp");
    }
}

fn clean_analysis(context: &Value) -> bool {
    context.as_object().is_some_and(|context| {
        context.len() == 3
            && context.get("diagnostics") == Some(&json!("noErrorsReported"))
            && context.get("errorCount") == Some(&json!(0))
            && context.get("anchorErrorCount") == Some(&json!(0))
    })
}

/// How to install the server a failed row's receipt names, as a warning;
/// `None` when the catalog knows no hint, `error` already states it, or
/// `error` is the failure of a server that was launched (an installed server
/// that fails says what to run in its own words).
pub(super) fn install_hint(receipt: Option<&Value>, error: &str) -> Option<String> {
    if octocode_lsp::config::failure_after_launch(error) {
        return None;
    }
    let command = receipt?.get("command").and_then(Value::as_str)?;
    let name = std::path::Path::new(command)
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or(command);
    let hint = octocode_lsp::config::install_hint(name)?;
    (!error.contains(&hint)).then(|| format!("No {name} server answered: {hint}."))
}

#[cfg(test)]
mod tests;
