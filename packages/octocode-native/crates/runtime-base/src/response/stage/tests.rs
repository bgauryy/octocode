use super::*;
use octocode_io::cancellation::Cancellation;
use octocode_test_support::json_fixture;
use serde_json::json;
use std::time::{Duration, Instant};

fn context() -> ExecutionContext {
    ExecutionContext {
        cancellation: Cancellation::new(),
        deadline: Some(Instant::now() + Duration::from_secs(30)),
        response_window: None,
        github_credential: None,
    }
}
fn run(value: Value) -> Result<ToolOutcome, ContractValidationError> {
    let mut structured = Sanitized::sealed(value);
    let mut failure = None;
    settle(
        ToolId::LocalFetch,
        &mut structured,
        &json_fixture(r#"{"queries": [{"path": "a.txt"}]}"#),
        &mut failure,
    )?;
    respond(
        StageInput {
            tool: ToolId::LocalFetch,
            structured,
            options: ResponsePageOptions::default(),
            failure,
            auto_page_chars: 20_000,
            allow_auto_paging: true,
        },
        None,
        &context(),
    )
    .expect("stage execution")
    .result
}

#[test]
fn invalid_rows_are_explicit_failures_and_do_not_remove_other_rows() {
    let outcome = run(json_fixture(
        r#"{
            "results": [
                {
                    "index": 0,
                    "data": {"path": "a.txt", "content": "exact\n", "totalLines": 1}
                },
                {
                    "index": 1,
                    "id": "bad-row",
                    "next": {"read": {"tool": "localFetch", "args": {"queries": [{"path": "a.txt"}]}}},
                    "related": [{"tool": "localFetch", "args": {"queries": [{"path": "a.txt"}]}}],
                    "pagination": {"currentPage": 1, "totalPages": 2, "hasMore": true},
                    "rowPart": {"part": 1, "totalParts": 2},
                    "staleExtraKey": 42,
                    "data": {"path": 7}
                }
            ]
        }"#,
    ))
    .expect("isolated error");
    assert_eq!(
        outcome.structured_content["results"]
            .as_array()
            .expect("rows")
            .len(),
        2
    );
    let bad = &outcome.structured_content["results"][1];
    assert_eq!(bad["status"], "error");
    assert!(bad.get("id").is_none(), "undeclared id must be stripped");
    assert!(bad.get("next").is_none(), "stale next must be stripped");
    assert!(
        bad.get("related").is_none(),
        "stale related must be stripped"
    );
    assert!(
        bad.get("pagination").is_none(),
        "stale pagination must be stripped"
    );
    assert!(
        bad.get("rowPart").is_none(),
        "stale rowPart must be stripped"
    );
    assert!(
        bad.get("staleExtraKey").is_none(),
        "extra keys must be stripped"
    );
    let failed = &bad["data"];
    assert_eq!(failed["errorCode"], "outputContractViolation");
    assert!(
        failed["hints"][0]
            .as_str()
            .expect("contract recovery")
            .contains("tool failure")
    );
    assert!(outcome.failure.is_some());
    assert!(!outcome.all_failed);
    assert!(
        outcome.structured_content["results"][0]["data"]["content"]
            .as_str()
            .expect("content")
            .contains("exact")
    );
}

#[test]
fn malformed_envelopes_are_rejected_before_snapshotting() {
    assert!(run(json_fixture(r#"{"results": "not an array"}"#)).is_err());
    assert!(
        run(json_fixture(
            r#"{"results": [], "responseWindow": "retired"}"#
        ))
        .is_err()
    );
}

#[test]
fn every_failed_row_is_required_for_all_failed() {
    assert!(response_all_failed(&json_fixture(
        r#"{
            "results": [
                {"index": 0, "status": "error", "data": {}},
                {"index": 1, "status": "error", "data": {}}
            ]
        }"#
    )));
    assert!(!response_all_failed(&json_fixture(
        r#"{
            "results": [
                {"index": 0, "status": "error", "data": {}},
                {"index": 1, "data": {}}
            ]
        }"#
    )));
    assert!(!response_all_failed(&json_fixture(r#"{"results": []}"#)));
}

#[test]
fn cancellation_preserves_its_failure_class() {
    assert_eq!(
        response_failure(ResponseError::Cancelled),
        ExecutionError::Cancelled
    );
}

/// A warning is the call's when every row states it: said once in the
/// envelope. One some rows state, and one a single row states, stays where
/// it is, as does every warning of a one-row response.
#[test]
fn a_warning_every_row_states_is_said_once_and_the_rest_stay_on_their_rows() {
    let row = |warnings: &[&str]| json!({"path": "a.txt", "content": "exact\n", "totalLines": 1, "warnings": warnings});
    let response = crate::test_support::staged_response(
        ToolId::LocalFetch,
        vec![
            row(&["shared", "two of three"]),
            row(&["two of three", "shared", "own"]),
            row(&["shared"]),
        ],
    );
    assert_eq!(
        response["warnings"],
        json_fixture(r#"["shared"]"#),
        "{response}"
    );
    let kept = |index: usize| response["results"][index]["data"]["warnings"].clone();
    assert_eq!(kept(0), json_fixture(r#"["two of three"]"#), "{response}");
    assert_eq!(
        kept(1),
        json_fixture(r#"["two of three", "own"]"#),
        "{response}"
    );
    assert!(
        response["results"][2]["data"].get("warnings").is_none(),
        "{response}"
    );
    let single = crate::test_support::staged_response(ToolId::LocalFetch, vec![row(&["shared"])]);
    assert!(single.get("warnings").is_none(), "{single}");
    assert_eq!(
        single["results"][0]["data"]["warnings"],
        json_fixture(r#"["shared"]"#),
        "{single}"
    );
}

/// A value is left out only beside the field it repeats, as served: a
/// references row's `matchCount` repeats `pagination.total` on one page of
/// several; the one page that holds every reference has no `pagination`, and
/// a floor states no `total`, so there the row states its count. A tool that
/// sizes a row measures what it serves.
#[test]
fn a_count_is_left_out_only_beside_the_total_it_repeats() {
    let row = |pagination: Value| {
        json!({
            "matchedFiles": 1,
            "files": [{"path": "src/lib.rs", "matchCount": 8, "matchedLines": [1, 2, 3]}],
            "matchCount": 8,
            "pagination": pagination,
        })
    };
    let served = |row: Value| {
        let mut response = crate::test_support::staged_response(ToolId::LspSearch, vec![row]);
        response["results"][0]["data"].take()
    };
    for (page, block) in [
        (
            "the one page",
            json_fixture(
                r#"{"unit": "matches", "offset": 0, "length": 8, "total": 8, "hasMore": false}"#,
            ),
        ),
        (
            "a floor",
            json_fixture(
                r#"{"unit": "matches", "offset": 0, "length": 3, "total": 8, "countScope": "loaded", "hasMore": true}"#,
            ),
        ),
    ] {
        let row = row(block);
        let data = served(row.clone());
        assert!(data.get("pagination").is_none(), "{page}: {data}");
        assert_eq!(data["matchCount"], 8, "{page}: {data}");
        assert_eq!(
            crate::response::read_share::published_row_chars(ToolId::LspSearch, &row),
            octocode_engine::json_size::utf16_units(&data).expect("size"),
            "{page}: sized as served: {data}"
        );
    }
    let data = served(row(json_fixture(
        r#"{"unit": "matches", "offset": 0, "length": 3, "total": 8, "hasMore": true}"#,
    )));
    assert_eq!(data["pagination"]["total"], 8, "{data}");
    assert!(data.get("matchCount").is_none(), "said once: {data}");
}

/// A saved page whose content no longer matches the snapshot its cursor
/// names (the stored response changed under it) cannot be cut: that is a
/// page to restart, not a failure of the worker.
#[test]
fn a_saved_page_that_no_longer_matches_its_snapshot_asks_for_a_restart() {
    let rows = (0..4)
        .map(|index| {
            json!({"index": index, "data": {
                "path": format!("f{index}.txt"),
                "content": format!("{}\n", "line of evidence ".repeat(40)),
                "totalLines": 1,
            }})
        })
        .collect::<Vec<_>>();
    let mut structured = Sanitized::sealed(json!({"results": rows}));
    let mut failure = None;
    let queries = json!({"queries": (0..4).map(|index| json!({"path": format!("f{index}.txt")})).collect::<Vec<_>>()});
    settle(ToolId::LocalFetch, &mut structured, &queries, &mut failure).expect("settled");
    let input = |structured, options| StageInput {
        tool: ToolId::LocalFetch,
        structured,
        options,
        failure: None,
        auto_page_chars: 20_000,
        allow_auto_paging: true,
    };
    let saved = |replayed| {
        Some(crate::response::page_model::SavedResponse {
            key: [7; 32],
            expires_at: "2099-01-01T00:00:00Z".to_owned(),
            replayed,
        })
    };
    let mut kept = None;
    let first = respond(
        input(
            structured,
            ResponsePageOptions {
                response_chars: Some(900),
                paging: true,
                saved: saved(false),
                ..Default::default()
            },
        ),
        Some(&mut kept),
        &context(),
    )
    .expect("first page");
    let seed = kept.expect("a paged response keeps its replay seed");
    let mut options = ResponsePageOptions {
        response_chars: Some(900),
        saved: saved(true),
        ..Default::default()
    };
    options.open(&first.next.expect("a later page"));
    options.response_snapshot = Some("a-snapshot-the-stored-page-does-not-have".into());
    let pages = super::super::pager::SavedPages::default();
    let Err(error) = respond_saved(
        input(Sanitized::sealed(Value::Null), options),
        &seed,
        &pages,
        &context(),
    ) else {
        panic!("the page does not match its snapshot");
    };
    let said = format!("{error:?}");
    assert!(
        !said.contains("WorkerFailed") && said.contains("Changed"),
        "{said}"
    );
}

/// Error rows use the same contract on every tool. Each fits on its own,
/// but together these rows exceed one default page in UTF-16 units.
#[test]
fn every_tool_pages_the_entire_batch_by_default_and_replays_each_row_once() {
    use crate::id::DEFAULT_RESPONSE_CHARS;
    use crate::response::{page_model::SavedResponse, rows::result_row};

    let detail = "🟢".repeat(DEFAULT_RESPONSE_CHARS / 5);
    let rows: Vec<_> = (0..3)
        .map(|index| {
            result_row(
                index,
                json!({
                    "errorCode": "invalidInput", "errorClass": "correctInput",
                    "error": format!("row {index} {detail}")
                }),
                Some("error"),
            )
        })
        .collect();
    for tool in ToolId::ALL {
        for expected in [&rows[..1], &rows[..]] {
            let full = Sanitized::sealed(json!({ "results": expected }));
            let mut options = ResponsePageOptions::default();
            let mut seen = Vec::new();
            let mut page = 0;
            loop {
                options.saved = Some(SavedResponse {
                    key: [7; 32],
                    expires_at: "2099-01-01T00:00:00Z".to_owned(),
                    replayed: page > 0,
                });
                let staged = respond(
                    StageInput {
                        tool,
                        structured: full.clone(),
                        options: options.clone(),
                        failure: None,
                        auto_page_chars: DEFAULT_RESPONSE_CHARS,
                        allow_auto_paging: true,
                    },
                    None,
                    &context(),
                )
                .expect("stage");
                assert_eq!(staged.paging, expected.len() > 1, "{tool:?}");
                let outcome = staged.result.expect("valid page");
                let batch = outcome.structured_content["results"]
                    .as_array()
                    .expect("rows");
                assert!(!batch.is_empty(), "{tool:?}");
                seen.extend_from_slice(batch);
                page += 1;
                let Some(cursor) = staged.next else { break };
                assert!(page < expected.len(), "{tool:?}");
                assert_eq!(cursor.offset, page, "{tool:?}");
                assert_eq!(cursor.length, DEFAULT_RESPONSE_CHARS, "{tool:?}");
                options.open(&cursor);
            }
            assert_eq!(page > 1, expected.len() > 1, "{tool:?}");
            assert_eq!(seen, expected, "{tool:?}");
        }
    }
}
