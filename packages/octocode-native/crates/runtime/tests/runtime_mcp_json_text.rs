//! The MCP text channel is JSON only: every `CallToolResult` carries exactly
//! one text block and no duplicate structured copy.

use crate::support::{Run as _, Workspace, clasify_runtime, hits_in_one_window, mcp_payload};
use octocode_native::runtime::ToolRuntime;
use octocode_test_support::json_fixture;
use serde_json::{Value, json};
use wiremock::matchers::{method, path};
use wiremock::{Mock, MockServer, Request, ResponseTemplate};

/// `result` has one JSON text block and no structuredContent.
fn assert_json_text(result: &Value) {
    assert!(result.get("structuredContent").is_none(), "{result}");
    let content = result["content"].as_array().expect("content array");
    assert_eq!(content.len(), 1, "{result}");
    assert_eq!(content[0]["type"], "text", "{result}");
    assert!(mcp_payload(result).is_object(), "{result}");
}

async fn mcp(runtime: &ToolRuntime, tool: &str, input: Value) -> Value {
    let result = runtime
        .run_mcp("mcp-json".into(), tool.into(), input)
        .await
        .expect("an MCP result");
    assert_json_text(&result);
    result
}

/// Matching lines one automatic page holds whole (a match renders in under
/// 64 characters): a smaller `responseChars` pages them.
fn lines(word: &str) -> String {
    (0..hits_in_one_window(64))
        .map(|index| format!("needle {word} {index}\n"))
        .collect()
}

#[tokio::test]
async fn an_unpaged_row_is_json_text() {
    let workspace = Workspace::new();
    let runtime = workspace.runtime(&[]);
    let file = workspace.write("a.txt", "alpha\nbeta\n");
    let result = mcp(&runtime, "localFetch", json!({"queries":[{"path":file}]})).await;
    assert!(mcp_payload(&result).get("next").is_none());
    assert_eq!(result["isError"], false);
    runtime.close().await;
}

/// Every page of `input`'s walk through `tool`, as MCP payloads; each page
/// is checked to be one JSON text block on the way.
async fn walk_pages(runtime: &ToolRuntime, tool: &str, input: Value) -> Vec<Value> {
    let mut pages = vec![mcp_payload(&mcp(runtime, tool, input).await)];
    while let Some(input) = pages
        .last()
        .and_then(|page| page.pointer("/next/input"))
        .cloned()
    {
        crate::support::assert_cursor_only(&input);
        pages.push(mcp_payload(&mcp(runtime, tool, input).await));
        assert!(pages.len() < 300, "finite response pages");
    }
    pages
}

/// Every page scope answers in JSON text: a search's fresh walk pages (a
/// localSearch page re-reads its walk from the row it stops at, so no later
/// page is a replay) and a saved row's replayed parts (an astSearch match
/// page split into parts).
#[tokio::test]
async fn every_page_and_its_saved_replay_is_json_text() {
    let workspace = Workspace::new();
    let runtime = workspace.runtime(&[]);
    let file = workspace.write("pages.txt", lines("paged"));
    let walked = walk_pages(
        &runtime,
        "localSearch",
        json!({"queries":[{"path":file,"matchString":["needle"]}],"responseChars":900}),
    )
    .await;
    assert!(walked.len() > 1, "the search pages");
    for page in &walked[1..] {
        assert!(page.get("replayed").is_none(), "a fresh walk page: {page}");
    }
    let source = workspace.write(
        "calls.ts",
        (0..120)
            .map(|index| format!("export const v{index} = old({index});\n"))
            .collect::<String>(),
    );
    let replayed = walk_pages(
        &runtime,
        "astSearch",
        json!({"queries":[{"operation":"match","path":source,"rule":{"pattern":"old($A)"}}],"responseChars":900}),
    )
    .await;
    assert!(replayed.len() > 1, "the match list pages");
    // A later part of a split row is the saved row's replay.
    let mut parts = 0;
    for page in &replayed {
        if page["results"][0]["rowPart"]["part"].as_u64() > Some(1) {
            parts += 1;
            assert_eq!(page["replayed"], true, "a saved part replays: {page}");
        }
    }
    assert!(parts > 0, "a row splits into parts");
    runtime.close().await;
}

#[tokio::test]
async fn a_tool_error_is_json_text() {
    let workspace = Workspace::new();
    let runtime = workspace.runtime(&[]);
    let result = mcp(
        &runtime,
        "localFetch",
        json_fixture(r#"{"queries": [{"path": "a.txt", "matchstring": "x"}]}"#),
    )
    .await;
    assert_eq!(result["isError"], true);
    assert_eq!(mcp_payload(&result)["errorCode"], "invalidInput");
    runtime.close().await;
}

#[tokio::test]
async fn a_batch_with_rejected_rows_is_json_text() {
    let workspace = Workspace::new();
    let runtime = workspace.runtime(&[]);
    let file = workspace.write("a.txt", lines("batch"));
    for length in [None, Some(1_500)] {
        let mut input = json!({"queries":[
            {"path":file},
            {"path":file,"matchstring":"x"}
        ]});
        if let Some(length) = length {
            input["responseChars"] = json!(length);
        }
        let result = mcp(&runtime, "localFetch", input).await;
        let payload = mcp_payload(&result);
        let rows = payload["results"].as_array().expect("rows");
        assert!(
            rows.iter().any(|row| row["status"] == "error"),
            "{length:?}: {result}"
        );
    }
    runtime.close().await;
}

#[tokio::test]
async fn clasify_receipts_are_json_text() {
    let server = MockServer::builder().start().await;
    Mock::given(method("POST"))
        .and(path("/v1/systemone"))
        .respond_with(|request: &Request| {
            let body: Value = serde_json::from_slice(&request.body).expect("provider body");
            let answers = body["questions"]
                .as_object()
                .expect("questions")
                .keys()
                .map(|id| (id.clone(), json_fixture(r#"{"type": "noul", "noul": 0.9}"#)))
                .collect::<serde_json::Map<_, _>>();
            ResponseTemplate::new(200).set_body_json(json!({
                "model":"jev-1.13.0",
                "answers":answers,
                "usage":{"input_tokens":40,"output_tokens":7}
            }))
        })
        .mount(&server)
        .await;
    let workspace = Workspace::new();
    let runtime = clasify_runtime(&workspace, &server, &[]);
    let result = mcp(
        &runtime,
        "clasify",
        json_fixture(
            r#"{
                "queries": [
                    {
                        "operation": "evaluate",
                        "content": "Update the configuration, then restart the service.",
                        "questions": {
                            "restart": {
                                "type": "noul",
                                "instructions": "Does the content require a restart?"
                            }
                        }
                    }
                ]
            }"#,
        ),
    )
    .await;
    assert!(
        mcp_payload(&result)["results"][0]["data"]["answers"].is_object(),
        "{result}"
    );
    runtime.close().await;
}
