//! Per-tool security matrix: every `ToolId` the contract declares passes the
//! same two gates, input and output, and the test lists no tool by hand.
//!
//! Input (a-c) runs the tool's own contract-valid row through
//! `ToolRuntime::admit_queries` and through `check_input` with the tool's
//! policy; output (d) injects secrets into the rows a call shapes (the error
//! row path and an evidence row) and reads the MCP result and the CLI-visible
//! structured value.

use super::construction_tests::runtime;
use octocode_runtime_base::contracts;
use octocode_runtime_base::id::ToolId;
use octocode_runtime_base::security::{ContentSecurity, InputPolicy};
use octocode_test_support::json_fixture;
use serde_json::{Value, json};

const TOKEN: &str = "ghp_a1B2c3D4e5F6g7H8i9J0k1L2m3N4o5P6q7R8";

fn policy(tool: ToolId) -> InputPolicy {
    InputPolicy::of(tool)
}

/// Authored first-call examples are the schema owner's executable cases.
fn examples(tool: ToolId) -> Vec<Value> {
    let examples: Vec<Value> = contracts::tool_contract(tool).expect("contract")["variants"]
        .as_array()
        .expect("variants")
        .iter()
        .filter_map(|variant| variant.get("example").cloned())
        .collect();
    assert!(!examples.is_empty(), "{tool:?}: no authored examples");
    for row in &examples {
        assert!(
            is_valid(tool, row),
            "{tool:?}: invalid authored example: {row}"
        );
    }
    examples
}

fn is_valid(tool: ToolId, row: &Value) -> bool {
    contracts::prepare_rows(tool.as_str(), input(row))
        .is_ok_and(|rows| rows.iter().all(Result::is_ok))
}

fn base_row(tool: ToolId) -> Value {
    examples(tool).into_iter().next().expect("authored example")
}

/// A caller string the contract admits without changing any sibling fields.
fn free_text_field(tool: ToolId, base: &Value, value: &str) -> Option<String> {
    base.as_object()
        .expect("example row")
        .iter()
        .filter(|(name, sample)| {
            // A local tool's path names a file on this machine: it may hold
            // a credential and is no free text.
            sample.is_string()
                && !(tool.is_local()
                    && matches!(name.as_str(), "path" | "paths" | "target" | "workspaceRoot"))
        })
        .find_map(|(name, _)| {
            let mut row = base.clone();
            row[name] = json!(value);
            is_valid(tool, &row).then(|| name.clone())
        })
}

fn input(row: &Value) -> Value {
    json!({"queries": [row]})
}

fn payload_text(result: &Result<super::admission::AdmittedRows, super::RuntimeError>) -> String {
    match result {
        Err(error) => format!("{} {:?}", error.message, error.payload),
        Ok(admitted) => format!("{} {:?}", json!(admitted.queries), admitted.rejected),
    }
}

#[test]
fn a_credential_is_refused_or_redacted_by_the_tools_input_policy() {
    let home = tempfile::tempdir().expect("home");
    let runtime = runtime(home.path(), &[]);
    for tool in ToolId::ALL {
        let found = examples(tool).into_iter().find_map(|mut base| {
            // Per-item evaluation now shows an array of evidence strings.
            // Exercise an actual element without dropping the other items.
            if base["content"][0].is_string() {
                base["content"][0] = json!(TOKEN);
                if is_valid(tool, &base) {
                    return Some((base, "content".to_owned()));
                }
                return None;
            }
            let field = free_text_field(tool, &base, TOKEN)?;
            base[&field] = json!(TOKEN);
            Some((base, field))
        });
        // A local tool whose only text is a path (graphBuild) holds no
        // field a credential is refused in: its path names a file here.
        let Some((row, field)) = found else {
            assert!(
                tool.is_local(),
                "{tool:?}: no query text field accepts a token"
            );
            continue;
        };
        let admitted = runtime.admit_queries(tool, &input(&row), false, false);
        let shown = payload_text(&admitted);
        assert!(
            !shown.contains(TOKEN),
            "{tool:?}.{field}: credential echoed: {shown}"
        );
        // The gate itself, with the tool's own policy.
        let input_policy = policy(tool);
        let checked = ContentSecurity::new().check_input(row, input_policy);
        let redacted_evidence = field == "content"
            && matches!(
                input_policy,
                InputPolicy::ClasifyEvidence { .. } | InputPolicy::LocalSnippet { .. }
            );
        if redacted_evidence {
            let checked = checked.expect("the gate redacts evidence in place");
            let admitted = admitted.expect("redacted evidence reaches the tool");
            let [query] = admitted.queries.as_slice() else {
                panic!("{tool:?}: the evidence row is admitted once");
            };
            let evidence = &checked[&field];
            assert!(
                evidence
                    .get(0)
                    .unwrap_or(evidence)
                    .as_str()
                    .is_some_and(|content| !content.contains(TOKEN)),
                "{tool:?}.{field}: the gate must retain redacted text"
            );
            assert_eq!(query[&field], checked[&field], "{tool:?}.{field}");
        } else {
            assert!(
                admitted
                    .as_ref()
                    .map_or(true, |rows| rows.queries.is_empty()),
                "{tool:?}.{field}: a credential-shaped query was admitted"
            );
            let issues = checked.expect_err("a credential is refused, not rewritten");
            assert!(
                issues
                    .iter()
                    .any(|issue| issue.rule_id == "security.credential"
                        && issue.path == [field.clone()]),
                "{tool:?}.{field}: {issues:?}"
            );
        }
    }
}

#[test]
fn a_dangerous_key_is_rejected_for_any_tool() {
    let security = ContentSecurity::new();
    for tool in ToolId::ALL {
        let base = base_row(tool);
        security
            .check_input(base.clone(), policy(tool))
            .unwrap_or_else(|issues| {
                panic!("{tool:?}: the contract-valid base row must pass the gate: {issues:?}")
            });
        for key in ["__proto__", "prototype", "constructor"] {
            for nested in [false, true] {
                let mut row = base.clone();
                if nested {
                    row["ext"] = json!({"outer": {key: {"polluted": true}}});
                } else {
                    row[key] = json_fixture(r#"{"polluted": true}"#);
                }
                let issues = security
                    .check_input(row.clone(), policy(tool))
                    .expect_err(&format!(
                        "{tool:?}: {key} (nested: {nested}) must be refused"
                    ));
                assert!(
                    issues.iter().all(|issue| issue.rule_id == "security.input"),
                    "{issues:?}"
                );
                assert!(
                    issues.iter().any(|issue| issue.message.contains(key)),
                    "{tool:?}: {issues:?}"
                );
            }
        }
    }
}

#[test]
fn oversized_or_too_deep_input_is_rejected_for_any_tool() {
    let home = tempfile::tempdir().expect("home");
    let runtime = runtime(home.path(), &[]);
    let security = ContentSecurity::new();
    let deep = (0..25).fold(json!("leaf"), |inner, _| json!({"n": inner}));
    for tool in ToolId::ALL {
        let base = base_row(tool);
        let limit = match policy(tool) {
            InputPolicy::Query | InputPolicy::LocalQuery | InputPolicy::LocalSnippet { .. } => {
                10_000
            }
            InputPolicy::ClasifyEvidence { content_limit } => content_limit,
        };
        let field = free_text_field(tool, &base, TOKEN).unwrap_or_else(|| "ext".to_owned());
        let mut long = base.clone();
        long[&field] = json!("a".repeat(limit + 1));
        let wide = {
            let mut row = base.clone();
            row["ext"] = json!(vec![
                "a";
                octocode_runtime_base::id::MAX_INPUT_ARRAY_ITEMS + 1
            ]);
            row
        };
        let mut nested = base.clone();
        nested["ext"] = deep.clone();
        for (what, row) in [
            ("long string", long),
            ("long array", wide),
            ("deep object", nested),
        ] {
            let issues = security
                .check_input(row.clone(), policy(tool))
                .expect_err(&format!("{tool:?}: {what} must be refused by the gate"));
            assert!(
                issues.iter().all(|issue| issue.rule_id == "security.input"),
                "{tool:?} {what}: {issues:?}"
            );
            let admitted = runtime.admit_queries(tool, &input(&row), false, false);
            assert!(
                admitted
                    .as_ref()
                    .map_or(true, |rows| rows.queries.is_empty()),
                "{tool:?}: {what} was admitted"
            );
        }
    }
}

/// (d) A rejected call of any tool whose error text or payload carries a
/// credential answers on every surface (MCP text content, CLI JSON and
/// terminal text) without it.
#[test]
fn a_credential_in_an_error_never_leaves_any_tool() {
    for tool in ToolId::ALL {
        let error = super::RuntimeError {
            code: octocode_contract_types::ErrorCode::ExecutionFailed,
            message: format!("upstream said {TOKEN}"),
            payload: Some(Box::new(json!({"error": format!("token {TOKEN}"),
                "details": [TOKEN],
                "errorCode": octocode_contract_types::ErrorCode::ExecutionFailed}))),
            validation_issues: None,
        };
        let projected = super::super::error::tool_error_result(tool.as_str(), &error);
        let mcp = super::super::error::mcp_result(tool.as_str(), Err(error)).expect("mcp");
        for (surface, shown) in [
            ("CLI JSON", projected.envelope.to_string()),
            ("CLI text", projected.text),
            ("MCP text", mcp.text),
        ] {
            assert!(!shown.contains(TOKEN), "{tool:?} {surface}: {shown}");
        }
    }
}

/// (d) Evidence that holds a credential (a local file a tool reads, lists
/// or searches, an inline snippet) reaches both channels redacted: the
/// output gate runs on every row a call shapes, before paging, so no page or
/// channel holds it. A token glued to the word before it (minified text,
/// `Bearerghp_…`) is hidden as one standing alone. structureSearch code shape
/// over a file hides it too ([`code_shape_hides_a_files_credential_on_both_channels`]).
#[tokio::test]
async fn a_credential_in_evidence_is_redacted_on_both_channels() {
    let home = tempfile::tempdir().expect("home");
    let runtime = runtime(home.path(), &[]);
    let file = home.path().join("leak.txt");
    std::fs::write(
        &file,
        format!("const token = \"{TOKEN}\";\nauth: Bearer{TOKEN}\nmin:aaa{TOKEN}_7{TOKEN}\n"),
    )
    .expect("fixture");
    let path = file.to_string_lossy().into_owned();
    let calls = [
        ("localFetch", json!({"queries":[{"path": path}]})),
        (
            "localSearch",
            json!({"queries":[{"rgCommand": format!("rg -i token '{path}'")}]}),
        ),
        (
            "structureSearch",
            json!({"queries":[{
                "operation":"match",
                "content": format!("const token = \"{TOKEN}\";\n"),
                "parser":"typescript",
                "rule":{"pattern":"const token = $VALUE"},
                "includeCaptures":true
            }]}),
        ),
    ];
    for (tool, input) in calls {
        for channel in [super::Channel::Cli, super::Channel::Mcp] {
            let admission = runtime.admit("matrix".into()).expect("admit");
            let outcome = runtime
                .execute(admission, tool.into(), input.clone(), channel)
                .await
                .expect("call");
            let shown = outcome.structured_content.to_string();
            assert!(
                shown.contains("token"),
                "{tool}: the evidence is read: {shown}"
            );
            assert!(!shown.contains(TOKEN), "{tool} {channel:?}: {shown}");
            if tool == "structureSearch" {
                // The hit is its line-first string, read back as its row.
                let hit =
                    &outcome.structured_content["results"][0]["data"]["files"][0]["matches"][0];
                let row = hit
                    .as_str()
                    .and_then(octocode_runtime_base::response::symbol_outline::hit_row)
                    .unwrap_or_else(|| hit.clone());
                let evidence = &row["value"];
                assert!(
                    evidence.as_str().is_some_and(|text| {
                        text.starts_with("const token = ") && text.contains("[REDACTED")
                    }),
                    "the tree matched the redacted declaration: {shown}"
                );
            }
            let mcp = super::super::error::mcp_result(tool, Ok(outcome)).expect("mcp");
            assert!(
                !mcp.text.contains(TOKEN),
                "{tool} {channel:?}: {}",
                mcp.text
            );
        }
    }
}

/// (d') structureSearch code shape matches a readable file's text as written
/// and hides a credential in it on both channels, as a read of the file
/// does. The token is fake.
#[tokio::test]
async fn code_shape_hides_a_files_credential_on_both_channels() {
    let home = tempfile::tempdir().expect("home");
    let runtime = runtime(home.path(), &[]);
    let file = home.path().join("leak.ts");
    std::fs::write(&file, format!("const token = \"{TOKEN}\";\n")).expect("fixture");
    let path = file.to_string_lossy().into_owned();
    for (tool, input) in [
        ("localFetch", json!({"queries":[{"path": path}]})),
        (
            "structureSearch",
            json!({"queries":[{
                "operation":"match",
                "path": path,
                "rule":{"pattern":"const token = $VALUE"},
                "includeCaptures":true
            }]}),
        ),
    ] {
        for channel in [super::Channel::Cli, super::Channel::Mcp] {
            let admission = runtime.admit("matrix".into()).expect("admit");
            let outcome = runtime
                .execute(admission, tool.into(), input.clone(), channel)
                .await
                .expect("call");
            let shown = outcome.structured_content.to_string();
            assert!(
                !shown.contains(TOKEN) && shown.contains("[REDACTED-"),
                "{tool} {channel:?}: {shown}"
            );
            let mcp = super::super::error::mcp_result(tool, Ok(outcome)).expect("mcp");
            assert!(
                !mcp.text.contains(TOKEN),
                "{tool} {channel:?}: {}",
                mcp.text
            );
        }
    }
}

/// A call of `tool`, which masks the files it cites, whose row shows line 2
/// of [`CONTEXT_SECRET`] at `path`. A tool newly declared to mask cited files
/// states its call here.
fn call_showing_line_two(tool: ToolId, path: &str) -> Value {
    match tool {
        ToolId::StructureSearch => json!({
            "operation": "match", "path": path, "rule": {"kind": "string"}, "includeCaptures": true
        }),
        ToolId::LspSearch => json!({
            "operation": "references", "path": path, "symbolName": "tail", "line": 1
        }),
        other => panic!("{other} masks the files it cites: state a call that shows their text"),
    }
}

/// A value that only line 2's neighbour (the credential's name) makes secret.
/// Fake.
const CONTEXT_VALUE: &str = "Vq7Zr2Lm5Xv9Tn4Bw7Kp1Hs3DfGj8Yc6";

/// (d'') Every tool declared to mask the files it cites
/// ([`octocode_runtime_base::id::SourceMasking`]) hides, on both channels, a
/// value its row shows without the context that makes it secret.
#[tokio::test]
async fn every_tool_that_masks_cited_files_hides_a_value_secret_by_context() {
    use octocode_runtime_base::id::SourceMasking;
    let line = format!("  \"{CONTEXT_VALUE}\" + tail;");
    assert!(
        ContentSecurity::new().sanitize_leaf(&line).is_none(),
        "the output gate alone keeps the line: only its file tells"
    );
    let home = tempfile::tempdir().expect("home");
    let runtime = runtime(home.path(), &[]);
    let file = home.path().join("context.ts");
    std::fs::write(
        &file,
        format!("const tail = String(1); const apiKey =\n{line}\nexport {{ apiKey }};\n"),
    )
    .expect("fixture");
    let path = file.to_string_lossy().into_owned();
    let masking = ToolId::ALL
        .into_iter()
        .filter(|tool| tool.source_masking(None) == SourceMasking::CitedFiles);
    for tool in masking {
        let input = json!({"queries": [call_showing_line_two(tool, &path)]});
        for channel in [super::Channel::Cli, super::Channel::Mcp] {
            let admission = runtime.admit("matrix".into()).expect("admit");
            let outcome = runtime
                .execute(admission, tool.as_str().into(), input.clone(), channel)
                .await
                .expect("call");
            let shown = outcome.structured_content.to_string();
            assert!(
                !shown.contains(CONTEXT_VALUE) && shown.contains("[REDACTED-"),
                "{tool} {channel:?}: {shown}"
            );
            let mcp = super::super::error::mcp_result(tool.as_str(), Ok(outcome)).expect("mcp");
            assert!(
                !mcp.text.contains(CONTEXT_VALUE),
                "{tool} {channel:?}: {}",
                mcp.text
            );
        }
    }
}

#[test]
fn a_local_tool_path_holding_a_credential_is_admitted_and_other_fields_are_not() {
    let security = ContentSecurity::new();
    for tool in ToolId::ALL.into_iter().filter(|tool| tool.is_local()) {
        let row = json!({"path": format!("deploy-{TOKEN}.txt")});
        let checked = security
            .check_input(row.clone(), policy(tool))
            .unwrap_or_else(|issues| panic!("{tool:?}: {issues:?}"));
        assert_eq!(checked["path"], row["path"], "{tool:?}");
        let other = json!({"path": "src", "matchString": TOKEN});
        assert!(
            security.check_input(other, policy(tool)).is_err(),
            "{tool:?}"
        );
    }
    let github = json!({"path": format!("deploy-{TOKEN}.txt")});
    assert!(security.check_input(github, InputPolicy::Query).is_err());
}
