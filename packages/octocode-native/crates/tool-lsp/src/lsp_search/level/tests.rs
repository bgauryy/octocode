use super::{install_hint, omit_healthy_receipt, stamp};
use octocode_test_support::json_fixture;
use serde_json::{Value, json};

fn stamped(mut row: Value) -> Value {
    stamp(&mut row);
    row
}

/// A row a server answered, or one whose server was available but failed,
/// is a server row; a row no engine answered is a text row; a level a rung
/// set stays; a row with no receipt answered nothing and gets none.
#[test]
fn every_receipt_names_the_rung_that_answered() {
    let server = stamped(json_fixture(
        r#"{"matches": [], "lsp": {"serverAvailable": true}}"#,
    ));
    assert_eq!(server["lsp"]["level"], "server", "{server}");
    let text = stamped(json_fixture(
        r#"{
            "status": "error",
            "errorCode": "serverUnavailable",
            "error": "No language server configured for .rb files.",
            "lsp": {"serverAvailable": false}
        }"#,
    ));
    assert_eq!(text["lsp"]["level"], "text", "{text}");
    assert!(
        text.get("warnings").is_none(),
        "no command, no hint: {text}"
    );
    let syntax = stamped(json_fixture(
        r#"{"lsp": {"serverAvailable": false, "level": "syntax"}}"#,
    ));
    assert_eq!(syntax["lsp"]["level"], "syntax");
    let restart = stamped(json_fixture(
        r#"{"status": "error", "errorCode": "staleSnapshot"}"#,
    ));
    assert!(restart.get("lsp").is_none(), "{restart}");
}

/// A text row whose server did not start names how to install it, once:
/// not again when the start error already says it.
#[test]
fn a_text_row_names_the_install_hint_of_its_server() {
    let row = stamped(json_fixture(
        r#"{
            "status": "error",
            "errorCode": "serverUnavailable",
            "error": "Language server failed to start.",
            "lsp": {
                "serverAvailable": false,
                "receipt": {"command": "/opt/bin/jdtls"}
            }
        }"#,
    ));
    let hint = octocode_lsp::config::install_hint("jdtls").expect("a jdtls hint");
    let warnings = row["warnings"].to_string();
    assert!(warnings.contains(&hint), "{row}");
    let receipt = json_fixture(r#"{"command": "jdtls"}"#);
    assert_eq!(
        install_hint(Some(&receipt), &format!("not found. {hint}")),
        None
    );
    assert_eq!(
        install_hint(Some(&json_fixture(r#"{"command": "solargraph"}"#)), ""),
        None
    );
    // A server that launched and failed says what to run itself.
    let rust = json_fixture(r#"{"command": "rust-analyzer", "source": "path"}"#);
    let launched = "LSP request initialize was not answered: LSP connection closed: the language server closed its output; server stderr: error: toolchain is not installed | help: run `rustup toolchain install`";
    assert_eq!(install_hint(Some(&rust), launched), None);
    assert!(install_hint(Some(&rust), "Language server failed to start.").is_some());
}

/// What a kept receipt states: every fact but the provider (the operation
/// names it), `serverAvailable` (the level says it) and a `server` level.
fn settled(lsp: &Value) -> Value {
    let mut lsp = lsp.clone();
    if let Some(fields) = lsp.as_object_mut() {
        fields.shift_remove("provider");
        fields.shift_remove("serverAvailable");
        if fields.get("level") == Some(&json!("server")) {
            fields.shift_remove("level");
        }
    }
    lsp
}

/// A receipt that only restates a healthy server answer (`server` level,
/// the operation's own provider, no errors) decides no next step: it is
/// omitted. Every deviation keeps every fact the level and operation do
/// not state.
#[test]
fn a_healthy_server_receipt_is_omitted_and_a_deviation_is_kept() {
    let clean = json_fixture(
        r#"{
            "serverAvailable": true,
            "level": "server",
            "provider": "referencesProvider",
            "analysisContext": {
                "diagnostics": "noErrorsReported",
                "errorCount": 0,
                "anchorErrorCount": 0
            }
        }"#,
    );
    let mut healthy = json!({"matches": [], "lsp": clean});
    omit_healthy_receipt(&mut healthy);
    assert!(healthy.get("lsp").is_none(), "{healthy}");

    let mut hover = json_fixture(
        r#"{
            "lsp": {
                "serverAvailable": true,
                "level": "server",
                "provider": "hoverProvider"
            }
        }"#,
    );
    omit_healthy_receipt(&mut hover);
    assert!(hover.get("lsp").is_none(), "{hover}");

    // A hierarchy the server answered by another request of its own is as
    // healthy as its own hierarchy answer: the route alone keeps no receipt.
    for route in super::SERVER_ROUTES {
        let mut lsp = clean.clone();
        lsp["source"] = json!(route);
        let mut row = json!({"matches": [{"line": 2}], "lsp": lsp});
        omit_healthy_receipt(&mut row);
        assert!(row.get("lsp").is_none(), "{route}: {row}");
    }

    let deviations = [
        (
            "errors",
            json_fixture(
                r#"{
                    "analysisContext": {
                        "diagnostics": "errors",
                        "errorCount": 2,
                        "anchorErrorCount": 0
                    }
                }"#,
            ),
        ),
        (
            "unavailable",
            json_fixture(r#"{"analysisContext": {"diagnostics": "unavailable"}}"#),
        ),
        (
            "source",
            json_fixture(r#"{"source": "native-graph-facts"}"#),
        ),
        ("level", json_fixture(r#"{"level": "syntax"}"#)),
        ("server", json_fixture(r#"{"serverAvailable": false}"#)),
    ];
    for (name, change) in deviations {
        let mut lsp = clean.clone();
        for (key, value) in change.as_object().unwrap() {
            lsp[key] = value.clone();
        }
        let mut row = json!({"lsp": lsp.clone()});
        omit_healthy_receipt(&mut row);
        assert_eq!(row["lsp"], settled(&lsp), "{name} keeps its receipt");
    }
}

/// clangd's compilation context explains a gap only: a complete answer with
/// a compile database drops it (and with it the receipt it alone kept); a
/// partial or empty row keeps it.
#[test]
fn a_compilation_context_shows_only_beside_a_gap() {
    let lsp = json_fixture(
        r#"{
            "serverAvailable": true,
            "level": "server",
            "provider": "definitionProvider",
            "analysisContext": {
                "diagnostics": "noErrorsReported",
                "errorCount": 0,
                "anchorErrorCount": 0,
                "compilation": {
                    "configuration": "found",
                    "command": "unverified",
                    "sources": ["compile_commands.json"]
                }
            }
        }"#,
    );
    let mut complete = json!({"matches": [{"line": 2}], "lsp": lsp});
    omit_healthy_receipt(&mut complete);
    assert!(complete.get("lsp").is_none(), "{complete}");
    for gap in [
        json_fixture(r#"{"isPartial": true, "partialReasons": ["noCompileDatabase"]}"#),
        json_fixture(r#"{"status": "empty"}"#),
    ] {
        let mut row = gap.clone();
        row["lsp"] = lsp.clone();
        omit_healthy_receipt(&mut row);
        assert_eq!(
            row["lsp"],
            settled(&lsp),
            "{gap} keeps the context that explains it"
        );
    }
}

/// What a row keeps of its `lsp` receipt once the page settles it (stamp,
/// then the healthy-receipt rule, as `execute_page` runs them): never the
/// provider (the operation names it) nor `serverAvailable` (the level says
/// it: true for ide and server, false for syntax and text), the level only
/// when it is not `server`, and every other fact it states.
#[test]
fn a_settled_receipt_states_only_what_the_level_and_operation_do_not() {
    let rows = [
        json_fixture(
            r#"{"status": "error", "error": "no server",
                "lsp": {"serverAvailable": false, "receipt": {"command": "x-ls", "source": "default"}}}"#,
        ),
        json_fixture(
            r#"{"partialReasons": ["documentAnalysisErrors"], "matches": [{"line": 2}],
                "lsp": {"serverAvailable": true, "provider": "referencesProvider",
                        "analysisContext": {"diagnostics": "errors", "errorCount": 2, "anchorErrorCount": 0}}}"#,
        ),
        json_fixture(
            r#"{"matches": [{"line": 2}],
                "lsp": {"serverAvailable": false, "level": "syntax", "provider": "definitionProvider",
                        "source": "native-graph-facts", "fellBackFrom": {"level": "server", "reason": "x"}}}"#,
        ),
        json_fixture(
            r#"{"status": "empty", "category": "noLocations",
                "lsp": {"serverAvailable": true, "provider": "definitionProvider"}}"#,
        ),
    ];
    for original in rows {
        let mut row = original.clone();
        stamp(&mut row);
        omit_healthy_receipt(&mut row);
        let Some(lsp) = row.get("lsp").and_then(serde_json::Value::as_object) else {
            continue;
        };
        assert!(!lsp.is_empty(), "{row}");
        assert!(lsp.get("provider").is_none(), "{row}");
        assert!(lsp.get("serverAvailable").is_none(), "{row}");
        assert_ne!(lsp.get("level"), Some(&json!("server")), "{row}");
        for (key, value) in original["lsp"].as_object().expect("receipt") {
            if !matches!(key.as_str(), "provider" | "serverAvailable" | "level") {
                assert_eq!(lsp.get(key), Some(value), "{key} kept: {row}");
            }
        }
    }
}
