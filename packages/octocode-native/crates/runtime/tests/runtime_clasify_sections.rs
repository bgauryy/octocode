//! clasify `operation: sections`: how each kind of named resource is
//! acquired. Every failure is that resource's own row, found before any
//! provider call; a sibling keeps its sections.

use crate::runtime_clasify::{clasify, sent};
use octocode_native::runtime::ToolRuntime;
use octocode_test_support::json_fixture;
use serde_json::{Value, json};
use wiremock::matchers::{method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

mod billed_walk;
mod concurrency;
mod resources;
mod resume;
mod retention;

/// Answers every question Noul 0.9.
async fn provider() -> MockServer {
    let server = MockServer::builder().start().await;
    Mock::given(method("POST"))
        .and(path("/v1/systemone"))
        .respond_with(|request: &wiremock::Request| {
            let body: Value = serde_json::from_slice(&request.body).expect("provider body");
            let answers = body["questions"]
                .as_object()
                .expect("questions")
                .keys()
                .map(|id| (id.clone(), json_fixture(r#"{"type": "noul", "noul": 0.9}"#)))
                .collect::<serde_json::Map<_, _>>();
            ResponseTemplate::new(200).set_body_json(json!({
                "model":"jev-1.13.0","answers":answers,
                "usage":{"input_tokens":10,"output_tokens":2}
            }))
        })
        .mount(&server)
        .await;
    server
}

async fn sections(runtime: &ToolRuntime, resources: Value) -> Value {
    sections_with_next(runtime, resources).await.0
}

/// [`sections`] with the input of the reply's one continuation (null when
/// the reply is finished).
async fn sections_with_next(runtime: &ToolRuntime, resources: Value) -> (Value, Value) {
    let out = clasify(
        runtime,
        vec![json!({
            "operation":"sections","resources":resources,"maxRequests":crate::runtime_clasify::budget::EVERY_PAGE,
            "questions":{"q":{"type":"noul","instructions":"Does this section say to restart?"}}
        })],
    )
    .await;
    (
        out["results"][0]["data"].clone(),
        out["next"]["input"].clone(),
    )
}

/// A sections plan packs its sections into as few requests as the provider's
/// windows take: one for a file that fits them, so without `maxRequests` it
/// runs within the one request per resource it names. With `maxRequests`
/// each page takes the sections whose packed first round fits the cap and
/// `next.nextPage` the rest: walking the pages judges every section once,
/// never past the cap per page.
#[tokio::test]
async fn a_sections_plan_is_bounded_by_its_max_requests_per_page() {
    use crate::support::Run as _;
    let provider = provider().await;
    let workspace = crate::support::Workspace::new();
    workspace.write("sections.rs", separate_functions(5));
    // More sections than one packed request holds: the cap pages them.
    let many = 2 * octocode_tool_clasify::selection::judge::PACKED_UNITS + 4;
    workspace.write("more.rs", separate_functions(many));
    let runtime = crate::support::clasify_runtime(&workspace, &provider, &[]);
    let row = |file: &str, max: Option<u64>| {
        let mut row = json!({
            "operation":"sections",
            "resources":{"file":{"tool":"localFetch","query":{"path":file}}},
            "questions":{"q":{"type":"noul","instructions":"Does this section say to restart?"}}
        });
        if let Some(max) = max {
            row["maxRequests"] = json!(max);
        }
        row
    };
    let out = clasify(&runtime, vec![row("sections.rs", None)]).await;
    let data = &out["results"][0]["data"];
    assert!(data.get("errorCode").is_none(), "{out}");
    assert_eq!(data["usage"]["calls"], 1, "one packed request: {out}");
    let file = &data["resources"]["file"];
    let total = file["coverage"]["totalSections"].as_u64().expect("total");
    assert!(total > 1, "several sections: {out}");
    assert_eq!(file["coverage"]["answered"], json!(total), "{out}");
    assert_eq!(provider_calls(&provider).await, 1);

    let cap = 2;
    let before = provider_calls(&provider).await as u64;
    let mut page = clasify(&runtime, vec![row("more.rs", Some(cap))]).await;
    let (mut spent, mut pages, mut judged) = (0, 0, 0);
    loop {
        let data = page["results"][0]["data"].clone();
        assert!(data.get("errorCode").is_none(), "{page}");
        let calls = data["usage"]["calls"].as_u64().unwrap_or(0);
        assert!(calls <= cap, "{calls} past the cap: {page}");
        spent += calls;
        pages += 1;
        judged += data["resources"]["file"]["sections"]
            .as_array()
            .map_or(0, Vec::len);
        let Some(next) = page.get("next").cloned() else {
            break;
        };
        page = runtime
            .run("page".into(), "clasify".into(), next["input"].clone())
            .await
            .expect("next page")
            .structured_content
            .into_value();
    }
    assert!(pages > 1, "the cap paged the plan");
    assert_eq!(judged, many, "each section once");
    assert_eq!(provider_calls(&provider).await as u64 - before, spent);
    runtime.close().await;
}

async fn provider_calls(server: &MockServer) -> usize {
    sent(server).await.len()
}

/// What the provider was asked to judge, one request body per call.
async fn judged(server: &MockServer) -> String {
    sent(server)
        .await
        .iter()
        .map(Value::to_string)
        .collect::<Vec<_>>()
        .join("\n")
}

fn error_code(resource: &Value) -> &Value {
    &resource["error"]["errorCode"]
}

/// A finished plan has no continuation that judges more: whatever `next`
/// holds is a `read`/`readN` of the judged lines, an executable localFetch or
/// ghGetFileContent continuation (a pinned cursor), never a page; or
/// `quiet`, the unbilled replay of the sections it held back.
pub(crate) fn assert_next_is_only_pinned_reads(out: &Value) {
    let Some(next) = out.get("next") else {
        return;
    };
    for (key, call) in next.as_object().expect("next is an object") {
        if key == "quiet" {
            assert_eq!(call["tool"], "clasify", "{call}");
            continue;
        }
        let index = key
            .strip_prefix("read")
            .unwrap_or_else(|| panic!("`next.{key}` is a continuation, not a read: {out:#}"));
        assert!(
            index.bytes().all(|byte| byte.is_ascii_digit()),
            "`next.{key}` is not read/readN: {out:#}"
        );
        assert!(
            matches!(
                call["tool"].as_str(),
                Some("localFetch" | "ghGetFileContent")
            ),
            "`next.{key}` is not a source read: {call}"
        );
        assert_eq!(call.get("kind"), None, "{call}");
        assert!(call["input"]["cursor"].is_string(), "pinned cursor: {call}");
    }
}

/// `count` functions, each over half a section page, so grouping keeps one
/// section per function.
pub(crate) fn separate_functions(count: usize) -> String {
    let padding = "x".repeat(4_100);
    (0..count)
        .map(|i| {
            format!(
                "pub fn section_{i}() {{\n    // {padding}\n    println!(\"restart {i}\");\n}}\n"
            )
        })
        .collect()
}
