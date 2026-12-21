use super::*;
use octocode_test_support::json_fixture;

fn query() -> LspSearchQuery {
    asking("definition")
}

fn asking(operation: &str) -> LspSearchQuery {
    serde_json::from_value(json!({
        "operation": operation,
        "path": "/repo/src/main.rs",
        "symbolName": "work",
        "line": 20,
        "workspaceRoot": "/repo"
    }))
    .expect("query")
}

#[test]
fn document_errors_are_not_limited_to_the_anchor_and_keep_context() {
    let mut row = json_fixture(r#"{"status": "empty", "path": "/repo/src/main.rs"}"#);
    let items = json_fixture(
        r#"[
            {
                "severity": "error",
                "message": "generated input unavailable",
                "line": 1
            }
        ]"#,
    );
    annotate_diagnostics(&mut row, &query(), Some(&items), 20);
    assert_eq!(
        row["lsp"]["analysisContext"],
        json_fixture(
            r#"{
                "diagnostics": "errors",
                "errorCount": 1,
                "anchorErrorCount": 0
            }"#
        )
    );
    assert_eq!(
        row["partialReasons"],
        json_fixture(r#"["documentAnalysisErrors"]"#)
    );
    let lead =
        octocode_runtime_base::test_support::checks::related_call(&row, "lspSearch", |input| {
            input["queries"][0]["operation"] == "diagnostic"
        });
    assert_eq!(
        lead["input"]["queries"][0],
        json_fixture(
            r#"{
                "operation": "diagnostic",
                "path": "/repo/src/main.rs",
                "workspaceRoot": "/repo"
            }"#
        )
    );
    octocode_runtime_base::contracts::validate("lspSearch", lead["input"].clone())
        .expect("valid follow-up");
}

/// A lookup that resolved is whole, whatever else the document reports: its
/// errors are counted, and the row is not partial. One that found nothing,
/// and a list of uses, may lack what an error hides.
#[test]
fn errors_elsewhere_in_the_document_leave_a_resolved_lookup_whole() {
    let items = json_fixture(r#"[{"severity": "error", "message": "no such module", "line": 3}]"#);
    let judged = |operation: &str, mut row: Value| {
        annotate_diagnostics(&mut row, &asking(operation), Some(&items), 20);
        assert_eq!(row["lsp"]["analysisContext"]["errorCount"], 1, "{row}");
        (row["isPartial"] == true, row.get("related").is_some())
    };
    let found = || json!({"matches": [{"path": "/repo/target.rs", "line": 4}]});
    for operation in ["definition", "typeDefinition", "hover"] {
        assert_eq!(judged(operation, found()), (false, false), "{operation}");
        assert_eq!(
            judged(operation, json!({"status": "empty"})),
            (true, true),
            "{operation}"
        );
    }
    for operation in ["references", "callers", "implementation", "subtypes"] {
        assert_eq!(judged(operation, found()), (true, true), "{operation}");
    }
}

#[test]
fn unavailable_and_complete_clean_diagnostics_stay_distinct() {
    let q = query();
    let mut unavailable = json_fixture(r#"{"status": "empty"}"#);
    annotate_diagnostics(&mut unavailable, &q, None, 20);
    assert_eq!(
        unavailable["lsp"]["analysisContext"],
        json_fixture(r#"{"diagnostics": "unavailable"}"#)
    );
    assert!(unavailable.get("isPartial").is_none());

    let items = json!([]);
    let mut clean = json_fixture(r#"{"status": "empty"}"#);
    annotate_diagnostics(&mut clean, &q, Some(&items), 20);
    assert_eq!(
        clean["lsp"]["analysisContext"]["diagnostics"],
        "noErrorsReported"
    );
    assert!(clean.get("isPartial").is_none());
}

#[test]
fn successful_answers_retain_their_evidence_when_diagnostics_degrade_coverage() {
    let mut row = json_fixture(
        r#"{
            "operation": "references",
            "matches": [{"path": "/repo/target.rs", "line": 4}]
        }"#,
    );
    let expected = row["matches"].clone();
    let items = json_fixture(r#"[{"severity": "error", "message": "bad configuration"}]"#);
    annotate_diagnostics(&mut row, &asking("references"), Some(&items), 20);
    assert_eq!(row["matches"], expected);
    assert_eq!(
        row["partialReasons"],
        json_fixture(r#"["documentAnalysisErrors"]"#)
    );

    let mut error = json_fixture(r#"{"status": "error", "error": "provider unavailable"}"#);
    let before = error.clone();
    annotate_diagnostics(&mut error, &query(), None, 20);
    assert_eq!(error, before);
}

/// A warning that quotes a language server's error is a message, judged by
/// the output gate as an error row is, though the row it stands in serves
/// its source as written (`JudgedLeaves::as_written`): the value the error
/// quotes is redacted in the agent's reply, while a hit of the same file
/// shows that line as written. A copy of the same rows that leaves this
/// machine (an egress) shows the value nowhere.
#[test]
fn a_quoted_anchor_error_is_redacted_where_its_source_line_is_served_as_written() {
    use octocode_runtime_base::{id::ToolId, response::rows as reply_rows, security};
    let token = format!("ghp_{}", "a1B2".repeat(9));
    let line = format!("GITHUB_TOKEN = \"{token}\"");
    // A reply of two rows of one file: the warned row, and one hit on the
    // line its error quotes.
    let reply = |message: &str, egress: bool| {
        let mut warned = json_fixture(r#"{"status": "empty", "path": "/repo/src/main.rs"}"#);
        let items =
            json!([{"severity":"error", "message": message, "line": 20, "source": "rustc"}]);
        annotate_diagnostics(&mut warned, &query(), Some(&items), 20);
        let hit = json!({"path": "/repo/src/main.rs", "matches": [{"line": 20, "value": line}]});
        let mut judged = security::JudgedLeaves::default();
        let mut rows = Vec::new();
        for (index, mut row) in [warned, hit].into_iter().enumerate() {
            let mut marks = security::JudgedLeaves::as_written();
            if egress {
                marks = marks.for_egress(&mut row, &[]);
            }
            judged.extend(marks.under(&format!("/results/{index}/data")));
            rows.push(reply_rows::result_row(index, row, None));
        }
        reply_rows::seal(
            ToolId::LspSearch,
            rows,
            &judged,
            &security::Admitted::default(),
            &security::ContentSecurity::new(),
            security::Pii::default(),
            || Ok::<_, std::convert::Infallible>(()),
        )
        .unwrap()
    };
    let warning = |reply: &Value| {
        reply["results"][0]["data"]["warnings"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .find(|warning| warning.contains("reports an error on line"))
            .map(str::to_owned)
            .unwrap_or_else(|| panic!("no anchor warning: {reply}"))
    };
    let source = |reply: &Value| reply["results"][1]["data"]["matches"][0]["value"].clone();
    let quoted = format!("expected `;`, found `{line}`");

    // The agent's reply: the message is judged, the source is as written.
    let served = reply(&quoted, false);
    let message = warning(&served);
    assert!(
        !message.contains(&token) && message.contains("[REDACTED-"),
        "{message}"
    );
    assert_eq!(source(&served), json!(line), "the source line as written");

    // The egress: neither the message nor the source shows the value.
    let egress = reply(&quoted, true);
    assert!(
        warning(&egress).contains("[REDACTED-"),
        "{}",
        warning(&egress)
    );
    let sent = source(&egress);
    assert!(
        sent.as_str()
            .is_some_and(|text| text.contains("[REDACTED-")),
        "{sent}"
    );
    assert!(!egress.to_string().contains(&token), "an egress shows it");

    // A message without a secret passes unchanged.
    let plain = warning(&reply("mismatched types", false));
    assert!(
        plain.contains("line 20: mismatched types (rustc)."),
        "{plain}"
    );
}

#[test]
fn an_empty_answer_quotes_only_the_first_anchor_error_and_counts_all_errors() {
    let mut row = json!({"status": "empty"});
    let items = json!([
        {"severity":"error","line":2,"message":"unrelated"},
        {"severity":"warning","line":20,"message":"warning"},
        {"severity":"error","line":20,"message":"first anchor"},
        {"severity":"error","line":20,"message":"second anchor"}
    ]);
    annotate_diagnostics(&mut row, &query(), Some(&items), 20);
    let context = &row["lsp"]["analysisContext"];
    assert_eq!(context["errorCount"], 3);
    assert_eq!(context["anchorErrorCount"], 2);
    let warning = row["warnings"][0].as_str().expect("anchor warning");
    assert!(
        warning.contains("first anchor") && warning.contains("1 more error"),
        "{warning}"
    );
    assert!(
        !warning.contains("unrelated") && !warning.contains("second anchor"),
        "{warning}"
    );
}
