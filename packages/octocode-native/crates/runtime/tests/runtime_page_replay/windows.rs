//! Response budgets preserve complete numbered source evidence on both transports.
use super::SHA;
use crate::support::{self, Run as _, Workspace};
use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use octocode_contract_types::ErrorCode;
use octocode_test_support::json_fixture;
use serde_json::{Value, json};
use wiremock::matchers::{method, path, query_param};
use wiremock::{Mock, MockServer, ResponseTemplate};

#[tokio::test]
async fn retired_window_controls_are_rejected() {
    let workspace = Workspace::new();
    workspace.write("one.txt", "source\n");
    let runtime = workspace.runtime(&[]);
    for field in [
        "responseOffset",
        "responseLength",
        "responseScope",
        "responseSnapshot",
    ] {
        let mut input = json_fixture(r#"{"queries": [{"path": "one.txt"}]}"#);
        input[field] = json!(0);
        let error = runtime
            .run("retired".into(), "localFetch".into(), input)
            .await
            .expect_err("unknown envelope field");
        assert_eq!(error.code, ErrorCode::InvalidInput);
    }
    runtime.close().await;
}

fn body() -> String {
    (0..400)
        .map(|line| format!("evidence_{line:04} 界😀\n"))
        .collect()
}

fn source_lines(output: &Value) -> Vec<String> {
    output["results"]
        .as_array()
        .into_iter()
        .flatten()
        .flat_map(|row| {
            row["data"]["content"]
                .as_str()
                .into_iter()
                .flat_map(str::lines)
                .filter_map(|line| line.find("evidence_").map(|start| line[start..].to_owned()))
        })
        .collect()
}

async fn assert_complete(runtime: &octocode_native::runtime::ToolRuntime, tool: &str, row: Value) {
    use octocode_native::runtime::Channel;
    for channel in [Channel::Cli, Channel::Mcp] {
        for budget in [2500, 10000] {
            let mut walker =
                support::checks::Walker::new(tool, json!({"queries":[row],"responseChars":budget}));
            while let Some(input) = walker.next_query() {
                let admission = runtime.admit("source-page".into()).expect("admit");
                let output = runtime
                    .execute(admission, tool.into(), input, channel)
                    .await
                    .expect("read")
                    .structured_content
                    .into_value();
                // Per-call provider metadata rides outside the page measure.
                let chars =
                    octocode_runtime_base::response::pager::budgeted_chars(&output).expect("page");
                assert_eq!(
                    output.get("oversized") == Some(&json!(true)),
                    octocode_runtime_base::response::pager::holds_value_over(
                        output.as_object().expect("envelope"),
                        tool.parse().expect("tool"),
                        budget
                    ),
                    "oversize must be explicit: {chars}/{budget} {output}"
                );
                walker.accept(support::checks::Page {
                    rows: source_lines(&output),
                    output,
                });
            }
            let walk = walker.finish();
            if budget == 2500 {
                assert!(walk.queries.len() > 1);
            }
            assert_eq!(
                walk.rows,
                body().lines().map(str::to_owned).collect::<Vec<_>>()
            );
        }
    }
}

/// B105 (i): a fresh first page drops the fields that echo its query after
/// the cut. A page the cut flagged only for those fields (a long echoed
/// `path`, the one value longer than these budgets) states no flag once they
/// go: `oversized` holds exactly when the delivered page holds a value
/// longer than its budget. The scan runs from below the whole file's
/// delivered page, where pages are wider than their budget, to past that
/// page plus the echo the cut counts.
#[tokio::test]
async fn a_fresh_first_page_is_oversized_only_when_what_it_delivers_is() {
    let workspace = Workspace::new();
    let file = format!("{}/f.txt", "d".repeat(200));
    workspace.write(&file, "one\ntwo\nthree\n");
    let runtime = workspace.runtime(&[]);
    let read = |budget: Option<usize>| {
        let mut query = json!({"queries":[{"path":file}]});
        if let Some(budget) = budget {
            query["responseChars"] = json!(budget);
        }
        let runtime = &runtime;
        async move {
            runtime
                .run("echo-page".into(), "localFetch".into(), query)
                .await
                .expect("read")
                .structured_content
                .into_value()
        }
    };
    // The whole file delivered on one page, and the echoed `path` entry the
    // cut measures beside it before the echo goes.
    let default = read(None).await;
    let row = &default["results"][0]["data"];
    assert_eq!(
        row["content"].as_str().expect("content"),
        octocode_runtime_base::response::numbered::fixture_rows("1\tone\n2\ttwo\n3\tthree\n"),
        "the default read holds the whole file: {default}"
    );
    assert!(
        row.get("pagination").is_none() && row.get("hasMore").is_none(),
        "{default}"
    );
    let whole = octocode_runtime_base::response::pager::budgeted_chars(&default).expect("page");
    let echo = serde_json::to_string(&json!({ "path": file }))
        .expect("echo")
        .len();
    assert!(
        whole / 2 < file.len(),
        "the scan starts below the echoed path"
    );
    let mut over = 0;
    for budget in (whole / 2..=whole + 2 * echo).step_by(5) {
        let output = read(Some(budget)).await;
        let chars = octocode_runtime_base::response::pager::budgeted_chars(&output).expect("page");
        over += usize::from(chars > budget);
        assert!(
            output["results"][0]["data"].get("path").is_none(),
            "{output}"
        );
        assert!(
            output.get("oversized").is_none(),
            "{chars}/{budget}: no value it delivers outgrows the budget: {output}"
        );
    }
    assert!(over > 0, "the scan reaches pages wider than their budget");
    runtime.close().await;
}

/// Walk a localFetch of `path` at `budget` on both transports: every row
/// part's `data.content` in delivery order, and every part's `data.path`.
async fn content_parts(
    runtime: &octocode_native::runtime::ToolRuntime,
    path: &str,
    budget: usize,
) -> Vec<(Vec<String>, Vec<Value>)> {
    use octocode_native::runtime::Channel;
    let mut walks = Vec::new();
    for channel in [Channel::Cli, Channel::Mcp] {
        let mut walker = support::checks::Walker::new(
            "localFetch",
            json!({"queries":[{"path":path,"view":"content"}],"responseChars":budget}),
        );
        let (mut paths, mut parts) = (Vec::new(), Vec::new());
        while let Some(input) = walker.next_query() {
            let admission = runtime.admit("b113-walk".into()).expect("admit");
            let output = runtime
                .execute(admission, "localFetch".into(), input, channel)
                .await
                .expect("read")
                .structured_content
                .into_value();
            let chars =
                octocode_runtime_base::response::pager::budgeted_chars(&output).expect("page");
            assert_eq!(
                output.get("oversized") == Some(&json!(true)),
                octocode_runtime_base::response::pager::holds_value_over(
                    output.as_object().expect("envelope"),
                    octocode_runtime_base::id::ToolId::LocalFetch,
                    budget
                ),
                "oversize must be explicit: {chars}/{budget} {output}"
            );
            let rows = output["results"].as_array().cloned().unwrap_or_default();
            paths.extend(rows.iter().map(|row| row["data"]["path"].clone()));
            parts.extend(
                rows.iter()
                    .map(|row| row["data"]["content"].as_str().unwrap_or("").to_owned()),
            );
            // Parts repeat empty strings by design: the walker checks the
            // page contract and leads, these checks the join.
            walker.accept(support::checks::Page {
                rows: Vec::new(),
                output,
            });
        }
        walker.finish();
        walks.push((parts, paths));
    }
    walks
}

/// B113: a row whose long `path` (an identity field) spans parts delivers
/// each `content` line once: later parts repeat the path whole and carry
/// the required `content` empty, so the joined parts equal the single-page
/// row's content at every budget.
#[tokio::test]
async fn a_long_path_row_delivers_each_content_line_once_across_its_parts() {
    let workspace = Workspace::new();
    let file = format!("{}/f.txt", "d".repeat(200));
    let text = "one\ntwo\nthree\n";
    workspace.write(&file, text);
    let runtime = workspace.runtime(&[]);
    let (whole, _) = content_parts(&runtime, &file, 100_000).await.remove(0);
    let single = whole.concat();
    assert!(single.contains("three"), "{single}");
    for budget in (460..=520).step_by(10) {
        for (parts, paths) in content_parts(&runtime, &file, budget).await {
            assert_eq!(parts.concat(), single, "budget {budget}: joined content");
            for line in ["one", "two", "three"] {
                let count = parts
                    .iter()
                    .flat_map(|part| part.lines())
                    .filter(|l| l.ends_with(line))
                    .count();
                assert_eq!(count, 1, "budget {budget}: {line} in {parts:?}");
            }
            // A fresh first page may drop the path its query echoes; every
            // part that names it names it whole.
            assert!(
                paths
                    .iter()
                    .all(|path| path.is_null() || path == &json!(file)),
                "budget {budget}: identity repeats whole: {paths:?}"
            );
        }
    }
    runtime.close().await;
}

/// A single `content` line longer than a byte window pages in byte windows
/// whose concatenation is the line.
#[tokio::test]
async fn a_single_huge_content_line_pages_in_windows() {
    let workspace = Workspace::new();
    let line = "界😀evidence ".repeat(300);
    workspace.write("huge.txt", format!("{line}\n"));
    let runtime = workspace.runtime(&[]);
    let budget = 800;
    assert!(line.len() > FLOOR);
    for (parts, _) in content_parts(&runtime, "huge.txt", budget).await {
        assert!(parts.len() > 1, "windows: {}", parts.len());
        assert!(parts.concat().contains(&line));
    }
    runtime.close().await;
}

/// The length past which a line is a long line, read in byte windows
/// (`docs/TOOL_DATA_CONTRACT.md`).
const FLOOR: usize = octocode_tools_shared::source_view::pagination::MIN_BYTE_PAGE;

/// A long line read at a narrow budget walks in byte windows that fit the
/// budget's page room, each served whole on one
/// page and flagged `oversized` only when it holds a value over the budget
/// ([`content_parts`] checks the flag on every page): a 40 KB line at 300
/// chars takes a call per window of that room, every byte once.
#[tokio::test]
async fn a_long_line_at_a_narrow_budget_takes_a_call_per_window_of_its_room() {
    use octocode_tools_shared::source_view::pagination::line_page_bytes;
    let workspace = Workspace::new();
    let line = "abcdefghij".repeat(4_000);
    let text = format!("{line}\n");
    workspace.write("long.txt", &text);
    let runtime = workspace.runtime(&[]);
    let budget = 300;
    let share = octocode_runtime_base::response::read_share::row_window(
        octocode_runtime_base::id::ToolId::LocalFetch,
        budget,
        1,
    );
    let room = line_page_bytes(Some(share));
    assert!((1..FLOOR).contains(&room), "a narrow room: {room}");
    // The fresh request's first page drops the row's `path`, which repeats
    // its query: that page's window takes that room too.
    let first_room = line_page_bytes(Some(
        share
            + octocode_runtime_base::response::read_share::echo_chars(
                octocode_runtime_base::id::ToolId::LocalFetch,
                &serde_json::json!({"path": "long.txt", "content": ""}),
                &serde_json::json!({"path": "long.txt"}),
            ),
    ));
    for (mut parts, _) in content_parts(&runtime, "long.txt", budget).await {
        // The file's one line starts on the first window, behind its gutter;
        // every later window continues it bare. The windows count the source.
        let first = parts
            .iter_mut()
            .find(|part| !part.is_empty())
            .expect("a window");
        *first = octocode_runtime_base::response::numbered::numbered_row(first)
            .filter(|row| row.line == 1)
            .expect("the line's gutter")
            .text
            .to_owned();
        let windows = parts
            .iter()
            .filter(|part| !part.is_empty())
            .collect::<Vec<_>>();
        assert!(
            windows
                .iter()
                .enumerate()
                .all(|(at, part)| part.len() <= if at == 0 { first_room } else { room }),
            "each window fits its {room}-char room ({first_room} on the first page): {:?}",
            windows.iter().map(|part| part.len()).collect::<Vec<_>>()
        );
        assert!(
            windows.len() <= text.len().div_ceil(room) + 1,
            "{} windows for {} bytes in {room}-char rooms",
            windows.len(),
            text.len()
        );
        assert_eq!(parts.concat(), text, "every byte once, in order");
    }
    runtime.close().await;
}

#[tokio::test]
async fn local_source_pages_preserve_numbered_unicode_lines_on_both_transports() {
    let workspace = Workspace::new();
    let file = workspace.write("source.txt", body());
    let runtime = workspace.runtime(&[]);
    assert_complete(&runtime, "localFetch", json!({"path":file})).await;
    runtime.close().await;
}

#[tokio::test]
async fn github_source_pages_preserve_numbered_unicode_lines_on_both_transports() {
    let server = MockServer::builder().start().await;
    let body = body();
    octocode_test_support::mock_http::list_in_trees(&server, "a", "b", "src/source.rs").await;
    Mock::given(method("GET")).and(path("/api/v3/repos/a/b/contents/src%2Fsource.rs")).and(query_param("ref",SHA)).respond_with(ResponseTemplate::new(200).set_body_json(json!({"type":"file","encoding":"base64","content":STANDARD.encode(&body),"size":body.len(),"sha":"f".repeat(40),"path":"src/source.rs"}))).mount(&server).await;
    let workspace = Workspace::new();
    let runtime = workspace.runtime(&[("GITHUB_API_URL", format!("{}/api/v3", server.uri()))]);
    assert_complete(
        &runtime,
        "ghGetFileContent",
        json!({"owner":"a","repo":"b","ref":SHA,"path":"src/source.rs"}),
    )
    .await;
    runtime.close().await;
}
