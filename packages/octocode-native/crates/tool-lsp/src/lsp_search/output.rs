//! lspSearch output facts for the shared response stages.
use octocode_contract_types::ErrorCode;
use octocode_runtime_base::response::output::{LIST_FILES_HINT, ToolOutput};
use serde_json::Value;

pub struct Output;

/// What to try after an lspSearch call timed out: the error says whether the
/// server was still working (a retry continues its load) or idle on the
/// request (a retry asks the same server the same thing); the rest works
/// without the server. The one Timeout tip, on a row and on a request-level
/// failure.
pub(super) const TIMEOUT_TIP: &str =
    "Retry once if the server was still working. If idle, inspect the source instead.";

/// The query's `operation` and whether it names a `path`: the two facts the
/// tips depend on.
fn shape(query: &Value) -> (&str, bool) {
    (
        query.get("operation").and_then(Value::as_str).unwrap_or(""),
        query.get("path").is_some_and(Value::is_string),
    )
}

/// The tip of a failure code, on a failed row and on a request-level
/// failure alike (the one place lspSearch failure tips are written);
/// A code shared by retryable and final causes names the row's `retryable`
/// flag; the message names the cause.
fn failure_hint(code: ErrorCode, query: &Value) -> Option<&'static str> {
    let (operation, has_path) = shape(query);
    Some(match code {
        // A stale or cancelled request is retryable; a relation the source
        // could not establish, or a request the server rejected, is final.
        ErrorCode::RequestFailed => {
            "Retry once if retryable. Otherwise verify the symbol in source."
        }
        // A closed connection restarts the server; a memory kill repeats,
        // and the row's text lead is all that is left.
        ErrorCode::ServerCrashed => {
            "Retry once if retryable to restart the server. After a memory kill, inspect the source."
        }
        // The server holds no build of the file (clangd: no compile
        // command; gopls: no package); retrying repeats it, project setup
        // changes it.
        ErrorCode::MissingConfiguration => {
            "Configure the server's project (clangd: compile_commands.json, compile_flags.txt or .clangd; gopls: the build tags that include the file, as GOFLAGS=-tags=…, or its module); retrying unchanged repeats this."
        }
        ErrorCode::NotAFile | ErrorCode::PathValidationFailed => LIST_FILES_HINT,
        ErrorCode::ServerUnavailable if operation == "workspaceSymbol" && !has_path => {
            "Provide path for a representative workspace source file so Octocode can select its language server."
        }
        ErrorCode::ServerUnavailable if has_path => {
            "Inspect the source. Retry LSP only after configuring a server for this file."
        }
        ErrorCode::ServerUnavailable => "Search for the symbol and verify candidates in source.",
        ErrorCode::CapabilityUnavailable if matches!(operation, "supertypes" | "subtypes") => {
            "This server cannot prove type hierarchy. Check the declarations in source."
        }
        ErrorCode::CapabilityUnavailable => "Use a supported LSP operation or check the source.",
        ErrorCode::Timeout => TIMEOUT_TIP,
        _ => return None,
    })
}

impl ToolOutput for Output {
    fn error_hint(&self, code: ErrorCode, query: &Value) -> Option<&'static str> {
        failure_hint(code, query)
    }
}
