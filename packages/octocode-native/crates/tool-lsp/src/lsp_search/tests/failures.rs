//! Failure rows: server errors on the anchor line, typed failure codes,
//! setup failures and the tip the response stage states for each.

use super::*;
use octocode_runtime_base::response::output::ToolOutput as _;
use octocode_test_support::json_fixture;

/// The tip the response stage states for `failure` on a row of `query`:
/// the one hint hook, keyed by the failure's code (shared codes first, then
/// lspSearch's own), never a tip the failure carries.
fn tip(failure: &LspFailure, query: &serde_json::Value) -> &'static str {
    octocode_runtime_base::response::rows::error_code_hint(
        &crate::lsp_search::Output,
        failure.code,
        query,
    )
    .unwrap_or_else(|| panic!("no tip for {:?}", failure.code))
}

/// An empty answer on a line the server itself failed to analyze is not
/// absence: the row is partial and names that error. Other document errors
/// remain evidence of degraded coverage without discarding returned results.
#[test]
fn an_empty_row_names_the_server_error_on_its_anchor_line() {
    let q = query(json_fixture(
        r#"{
            "operation": "definition",
            "path": "/repo/k.cu",
            "symbolName": "scale",
            "line": 7
        }"#,
    ));
    let diagnostics = diagnostic_items(Some(json_fixture(
        r#"[
            {
                "severity": 1,
                "source": "clang",
                "message": "Use of undeclared identifier 'cudaConfigureCall'\n\nnote: here",
                "range": {
                    "start": {"line": 6, "character": 2},
                    "end": {"line": 6, "character": 7}
                }
            },
            {
                "severity": 1,
                "message": "Unknown type name 'dim3'",
                "range": {
                    "start": {"line": 5, "character": 0},
                    "end": {"line": 7, "character": 1}
                }
            },
            {
                "severity": 2,
                "message": "unused variable",
                "range": {
                    "start": {"line": 6, "character": 0},
                    "end": {"line": 6, "character": 1}
                }
            },
            {
                "severity": 1,
                "message": "elsewhere",
                "range": {
                    "start": {"line": 1, "character": 0},
                    "end": {"line": 1, "character": 1}
                }
            }
        ]"#,
    )));
    let mut row = empty(
        &q,
        "noLocations",
        Some("definitionProvider returned no locations"),
        true,
    );
    super::super::analysis_context::annotate_diagnostics(&mut row, &q, Some(&diagnostics), 7);
    assert_eq!(row["isPartial"], true, "{row}");
    assert_eq!(
        row["partialReasons"],
        json_fixture(r#"["anchorLineError"]"#),
        "{row}"
    );
    let warnings = row["warnings"].as_array().expect("warnings");
    assert_eq!(warnings.len(), 1, "{row}");
    let warning = warnings[0].as_str().expect("text");
    // The first error on the line, whole (its first line), with its source;
    // the other error spanning the line is counted.
    assert!(warning.contains("line 7"), "{warning}");
    assert!(
        warning.contains("Use of undeclared identifier 'cudaConfigureCall' (clang)"),
        "{warning}"
    );
    assert!(warning.contains("1 more error"), "{warning}");
    assert!(!warning.contains("note: here"), "{warning}");
    assert!(
        !warning.contains("unused variable") && !warning.contains("elsewhere"),
        "{warning}"
    );
    // The whole list stays one call away.
    let lead =
        &octocode_runtime_base::test_support::checks::related_call(&row, "lspSearch", |input| {
            input["queries"][0]["operation"] == "diagnostic"
        });
    assert_eq!(lead["tool"], "lspSearch", "{row}");
    assert_eq!(
        lead["input"]["queries"][0],
        json_fixture(r#"{"operation": "diagnostic", "path": "/repo/k.cu"}"#),
        "{row}"
    );
    octocode_runtime_base::contracts::validate_output("lspSearch", &public_row(&row))
        .expect("the marked empty row satisfies the output contract");

    // Errors elsewhere can still make an empty semantic answer incomplete.
    let mut clean = empty(
        &q,
        "noLocations",
        Some("definitionProvider returned no locations"),
        true,
    );
    super::super::analysis_context::annotate_diagnostics(&mut clean, &q, Some(&diagnostics), 4);
    assert_eq!(
        clean["partialReasons"],
        json_fixture(r#"["documentAnalysisErrors"]"#)
    );
    // Returned evidence remains available with its degraded coverage.
    let mut found = json_fixture(
        r#"{
            "operation": "definition",
            "matches": [{"path": "/repo/k.cu"}]
        }"#,
    );
    let before = found["matches"].clone();
    super::super::analysis_context::annotate_diagnostics(&mut found, &q, Some(&diagnostics), 7);
    assert_eq!(found["matches"], before);
    assert_eq!(
        found["partialReasons"],
        json_fixture(r#"["documentAnalysisErrors"]"#)
    );
}

#[test]
fn path_policy_denials_are_file_access_failures_not_missing_servers() {
    let denied = LspFailure::path_denied(octocode_runtime_base::policy::PolicyError::new(
        octocode_runtime_base::policy::PolicyErrorCode::OutsideAllowedRoots,
        "Path '/etc/hosts' is outside allowed directories",
    ));
    assert_eq!(denied.code, ErrorCode::OutsideAllowedRoots);
    assert!(!denied.retryable);
    assert!(
        tip(&denied, &serde_json::Value::Null).contains("ALLOWED_PATHS"),
        "{}",
        tip(&denied, &serde_json::Value::Null)
    );
    let missing = LspFailure::path_denied(octocode_runtime_base::policy::PolicyError::new(
        octocode_runtime_base::policy::PolicyErrorCode::NotFound,
        "missing",
    ));
    assert_eq!(missing.code, ErrorCode::NotFound);
    // Every other refusal sends the caller to verify the path, as local
    // reads do; none is told to fall back to a search for candidates.
    for code in [
        octocode_runtime_base::policy::PolicyErrorCode::NotFound,
        octocode_runtime_base::policy::PolicyErrorCode::NotRegular,
        octocode_runtime_base::policy::PolicyErrorCode::Io,
    ] {
        let refused = LspFailure::path_denied(octocode_runtime_base::policy::PolicyError::new(
            code, "refused",
        ));
        let text = tip(&refused, &serde_json::Value::Null);
        // A missing path takes the shared, tool-neutral recovery.
        let lists = if code == octocode_runtime_base::policy::PolicyErrorCode::NotFound {
            "parent directory"
        } else {
            "directory listing"
        };
        assert!(
            text.contains(lists)
                && text.contains("retry with")
                && text.contains("exact")
                && text.contains("path")
                && !text.contains("structureSearch"),
            "{code:?}: {text}"
        );
    }
    // A binary file exists: verifying its path cannot help, so it gets the
    // one binary recovery every tool gives.
    let binary = LspFailure::path_denied(octocode_runtime_base::policy::PolicyError::new(
        octocode_runtime_base::policy::PolicyErrorCode::BinaryContent,
        "refused",
    ));
    assert_eq!(
        tip(&binary, &serde_json::Value::Null),
        octocode_runtime_base::response::rows::error_code_hint(
            &octocode_runtime_base::response::output::SharedOutput,
            ErrorCode::BinaryFileUnsupported,
            &serde_json::Value::Null,
        )
        .expect("shared binary tip")
    );
}

#[test]
fn engine_errors_map_to_typed_failures_not_one_unavailable_code() {
    use octocode_engine::error::{Error, RpcError};
    let rpc = |code: i64, data: serde_json::Value| {
        LspFailure::from(Error::rpc(RpcError::from_value(serde_json::json!({
            "code": code,
            "message": "server said no",
            "data": data
        }))))
    };
    let timeout = LspFailure::from(Error::timeout("request timed out"));
    assert_eq!(
        (timeout.code, timeout.retryable),
        (ErrorCode::Timeout, true)
    );
    let idle = LspFailure::from(Error::with_kind(
        octocode_engine::error::ErrorKind::IdleTimeout,
        "server idle",
    ));
    assert_eq!((idle.code, idle.retryable), (ErrorCode::Timeout, false));
    let closed = LspFailure::from(Error::connection_closed("LSP connection closed"));
    assert_eq!(
        (closed.code, closed.retryable),
        (ErrorCode::ServerCrashed, true)
    );
    let missing = rpc(-32601, serde_json::Value::Null);
    assert_eq!(
        (missing.code, missing.retryable),
        (ErrorCode::CapabilityUnavailable, false)
    );
    for code in [-32801, -32802] {
        let stale = rpc(code, serde_json::Value::Null);
        assert_eq!(
            (stale.code, stale.retryable),
            (ErrorCode::RequestFailed, true)
        );
    }
    let invalid = rpc(-32602, serde_json::Value::Null);
    assert_eq!(
        (invalid.code, invalid.retryable),
        (ErrorCode::RequestFailed, false)
    );
    let other = LspFailure::from(octocode_engine::error::Error::new("boom"));
    assert_eq!(
        (other.code, other.retryable),
        (ErrorCode::RequestFailed, true)
    );
    assert!(timeout.message.contains("timed out"));
}

/// clangd answers `invalid AST` (-32001) for a file it holds no compile
/// command for. Asking again repeats it, so it is a typed setup failure whose
/// hint names the project files that fix it, not a retryable generic one;
/// any other -32001 stays what it was.
#[test]
fn clangd_invalid_ast_is_a_non_retryable_setup_failure_naming_the_fix() {
    use octocode_engine::error::{Error, RpcError};
    let rpc = |message: &str| {
        LspFailure::from(Error::rpc(RpcError::from_value(serde_json::json!({
            "code": -32001,
            "message": message
        }))))
    };
    let invalid = rpc("invalid AST");
    assert_eq!(
        (invalid.code, invalid.retryable, invalid.lexical_fallback),
        (ErrorCode::MissingConfiguration, false, false)
    );
    let hint = tip(&invalid, &serde_json::Value::Null);
    assert!(!hint.contains("Retry once"), "{hint}");
    for fix in ["compile_commands.json", "compile_flags.txt", ".clangd"] {
        assert!(hint.contains(fix), "{fix}: {hint}");
    }
    assert!(
        invalid.message.contains("invalid AST"),
        "{}",
        invalid.message
    );

    let other = rpc("something else broke");
    assert_eq!(
        (other.code, other.retryable),
        (ErrorCode::RequestFailed, true)
    );
    let other_code = LspFailure::from(Error::rpc(RpcError::from_value(json_fixture(
        r#"{"code": -32603, "message": "invalid AST"}"#,
    ))));
    assert_eq!(
        (other_code.code, other_code.retryable),
        (ErrorCode::RequestFailed, true),
        "only clangd's -32001 is the invalid-AST answer"
    );
}

/// gopls answers code 0 `no package metadata for file <uri>` for a file no
/// package holds (its build tags exclude it, or it lies outside every
/// module). Asking again repeats it, so it is the same setup failure as
/// clangd's, its tip naming the build tags; any other code-0 answer stays a
/// retryable request failure.
#[test]
fn gopls_file_outside_every_package_is_a_non_retryable_setup_failure() {
    use octocode_engine::error::{Error, RpcError};
    let rpc = |code: i64, message: &str| {
        LspFailure::from(Error::rpc(RpcError::from_value(serde_json::json!({
            "code": code,
            "message": message
        }))))
    };
    let outside = rpc(
        0,
        "no package metadata for file file:///repo/model/labels/labels_slicelabels.go",
    );
    assert_eq!(
        (outside.code, outside.retryable, outside.lexical_fallback),
        (ErrorCode::MissingConfiguration, false, false)
    );
    let hint = tip(&outside, &serde_json::Value::Null);
    assert!(!hint.contains("Retry once"), "{hint}");
    assert!(hint.contains("GOFLAGS=-tags="), "{hint}");
    assert!(
        outside.message.contains("labels_slicelabels.go"),
        "{}",
        outside.message
    );

    let other = rpc(0, "something else broke");
    assert_eq!(
        (other.code, other.retryable),
        (ErrorCode::RequestFailed, true)
    );
    let other_code = rpc(-32603, "no package metadata for file file:///repo/main.go");
    assert_eq!(
        (other_code.code, other_code.retryable),
        (ErrorCode::RequestFailed, true),
        "only gopls's code-0 answer is the no-package answer"
    );
}

/// A failure's tip names only fields the caller's query can carry: the
/// schema's `workspaceRoot` is for `workspaceSymbol` without a path, so a
/// tip for any other operation must not send the caller to narrow it.
#[test]
fn failure_tips_never_name_workspace_root_outside_workspace_symbol() {
    use octocode_engine::error::Error;
    let anchored = query(json_fixture(
        r#"{
            "operation": "implementation",
            "path": "/repo/src/lib.ts",
            "symbolName": "IDisposable",
            "line": 3
        }"#,
    ));
    let engine = [
        Error::timeout("request timed out"),
        Error::connection_closed("LSP connection closed"),
        Error::resource_exhausted("server stopped for its memory"),
    ];
    let row = lsp_search_query::to_row(&anchored);
    let mut tips = engine
        .iter()
        .map(|error| tip(&LspFailure::from_engine(error), &row).to_owned())
        .collect::<Vec<_>>();
    tips.push(tip(&LspFailure::overdue("no answer".into()), &row).to_owned());
    for code in [
        ErrorCode::Timeout,
        ErrorCode::ServerUnavailable,
        ErrorCode::CapabilityUnavailable,
        ErrorCode::FileTooLarge,
        // Any other code: the generic tip.
        ErrorCode::RequestFailed,
        ErrorCode::NotFound,
    ] {
        tips.extend(
            crate::lsp_search::Output
                .error_hint(code, &row)
                .map(str::to_owned),
        );
    }
    for tip in tips {
        assert!(!tip.contains("workspaceRoot"), "{tip}");
    }
}

/// A timeout's recovery must also work in an LSP-only session.
#[test]
fn timeout_distinguishes_working_from_idle_without_assuming_peer_tools() {
    let timeout = LspFailure::from_engine(&octocode_engine::error::Error::timeout("slow"));
    let text = tip(&timeout, &serde_json::Value::Null);
    for word in ["Retry", "still working", "idle", "source"] {
        assert!(text.contains(word), "{text}");
    }
    for tool in ["structureSearch", "localSearch", "localFetch"] {
        assert!(!text.contains(tool), "{text}");
    }
}

/// One code stands for retryable and final causes alike (a stale request,
/// a rejected one, a relation the source could not establish; a closed
/// connection, a memory kill), so its one tip names the row's `retryable`
/// flag, the retry it allows, and the reads that work without the server.
/// Every typed failure gets a tip of its own code, never the generic one.
#[test]
fn each_failure_code_gets_its_own_tip_naming_retry_and_the_fallback() {
    use octocode_engine::error::{Error, RpcError};
    let rpc = |code: i64, message: &str| {
        LspFailure::from(Error::rpc(RpcError::from_value(serde_json::json!({
            "code": code, "message": message
        }))))
    };
    let generic = octocode_runtime_base::response::rows::error_code_hint(
        &crate::lsp_search::Output,
        ErrorCode::ExecutionFailed,
        &serde_json::Value::Null,
    )
    .expect("shared execution failure tip");
    let failures = [
        LspFailure::invalid_query("lspSearch requires path or workspaceRoot"),
        LspFailure::unestablished("base type unresolved"),
        rpc(-32801, "content modified"),
        rpc(-32602, "bad params"),
        LspFailure::from(octocode_engine::error::Error::new("boom")),
        LspFailure::from(Error::connection_closed("LSP connection closed")),
        LspFailure::from(Error::resource_exhausted("memory cap exceeded")),
        rpc(-32001, "invalid AST"),
        rpc(-32601, "method not found"),
        LspFailure::overdue("no answer".into()),
    ];
    for failure in &failures[1..] {
        let text = tip(failure, &serde_json::Value::Null);
        assert_ne!(text, generic, "{failure:?}");
    }
    for failure in failures.iter().filter(|failure| {
        matches!(
            failure.code,
            ErrorCode::RequestFailed | ErrorCode::ServerCrashed
        )
    }) {
        let text = tip(failure, &serde_json::Value::Null);
        for word in ["Retry once if retryable", "source"] {
            assert!(text.contains(word), "{word}: {text}");
        }
    }
    // The error names the field; a rejected input carries no recovery text.
    assert_eq!(failures[0].code, ErrorCode::InvalidInput);
    assert_eq!(
        octocode_runtime_base::response::rows::error_code_hint(
            &crate::lsp_search::Output,
            failures[0].code,
            &serde_json::Value::Null,
        ),
        None
    );
}

#[test]
fn a_memory_exhausted_server_is_final_with_explicit_acquisition_leads() {
    let error = octocode_engine::error::Error::resource_exhausted("server exceeded memory cap");
    let failure = LspFailure::from_engine(&error);
    assert_eq!(failure.code, ErrorCode::ServerCrashed);
    assert!(!failure.retryable);
    let q = query(json_fixture(
        r#"{
            "operation": "callers",
            "path": "/repo/a.ts",
            "symbolName": "run",
            "line": 3,
            "depth": 3,
            "importerPage": 2,
            "page": 2,
            "snapshot": "saved",
            "workspaceRoot": "/repo",
            "occurrence": 1
        }"#,
    ));
    let row = failure.row(&q, "file:///repo/a.ts");
    assert!(row.get("next").is_none());
    let calls = row["related"].as_array().expect("related");
    assert!(calls.iter().all(|call| call["kind"] == "related"));
    let references = &calls
        .iter()
        .find(|call| call["tool"] == "lspSearch")
        .expect("references")["input"]["queries"][0];
    assert_eq!(references["operation"], "references");
    assert_eq!(references["occurrence"], 1);
    for field in octocode_runtime_base::contracts::state_fields(ToolId::LspSearch) {
        assert!(references.get(field).is_none());
    }
    public_row(&row);
}
