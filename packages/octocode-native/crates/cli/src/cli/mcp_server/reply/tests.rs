//! End-to-end MCP reply tests against a real runtime.
use super::*;
use octocode_native::runtime::error::tool_error_result;
use octocode_native::runtime::{Channel, HostOptions, ToolRuntime};
use octocode_runtime_base::response::wire::wire_json;
use serde_json::json;
use std::collections::BTreeMap;

/// Pages a walk may take before it counts as not ending.
const WALK_BOUND: usize = 400;
/// Lines of the paged file: several pages at [`PAGE_CHARS`].
const FILE_LINES: usize = 150;
/// A response size that pages the fixture's file and its search.
const PAGE_CHARS: u64 = 700;
/// Files of the search fixture and hits in each.
const SEARCH_FILES: [&str; 3] = ["src/a/one.rs", "src/a/two.rs", "src/b/three.rs"];
const HITS_PER_FILE: usize = 24;

fn file_line(number: usize) -> String {
    format!("row {number:03} of the fixture")
}

/// A token in a format the output gate redacts, built here so the source
/// holds none.
fn secret() -> String {
    format!("ghp_{}", "a1B2".repeat(9))
}

struct Session {
    _home: tempfile::TempDir,
    _repo: tempfile::TempDir,
    runtime: ToolRuntime,
    calls: u64,
}

/// One reply, and the JSON projection of the outcome it was made from.
struct Answer {
    text: String,
    is_error: bool,
    json: String,
}

impl Session {
    fn new() -> Self {
        let home = tempfile::tempdir().expect("home");
        let repo = tempfile::tempdir().expect("repo");
        let root = repo.path();
        std::fs::create_dir_all(root.join(".git")).expect("git");
        for dir in ["src/a", "src/b"] {
            std::fs::create_dir_all(root.join(dir)).expect("dir");
        }
        let lines: Vec<String> = (1..=FILE_LINES).map(file_line).collect();
        std::fs::write(root.join("src/big.txt"), lines.join("\n") + "\n").expect("file");
        for path in SEARCH_FILES {
            std::fs::write(root.join(path), search_source(path)).expect("source");
        }
        std::fs::write(
            root.join("src/secret.txt"),
            format!("before\ntoken = \"{}\"\nafter\n", secret()),
        )
        .expect("secret");
        let env = BTreeMap::from([
            (
                "OCTOCODE_HOME".to_owned(),
                home.path().to_string_lossy().into_owned(),
            ),
            ("OCTOCODE_ENABLE_LOCAL".to_owned(), "true".to_owned()),
            ("PATH".to_owned(), "/usr/bin:/bin".to_owned()),
        ]);
        let runtime = ToolRuntime::from_host(HostOptions {
            cwd: Some(root.to_path_buf()),
            env: Some(env),
            ..crate::cli::mcp_server::mcp_host()
        })
        .expect("runtime");
        Self {
            _home: home,
            _repo: repo,
            runtime,
            calls: 0,
        }
    }

    /// One `tools/call` as the handler runs it in process.
    async fn call(&mut self, tool: &str, input: Value) -> Answer {
        self.calls += 1;
        let result = match self.runtime.admit_with(format!("mcp-{}", self.calls), None) {
            Ok(admission) => {
                self.runtime
                    .execute(admission, tool.to_owned(), input.clone(), Channel::Mcp)
                    .await
            }
            Err(error) => Err(error),
        };
        let json = match &result {
            Ok(outcome) => wire_json(&outcome.structured_content),
            Err(error) => wire_json(&tool_error_result(tool, error).envelope),
        };
        let McpResult { text, is_error } = reply(tool, result, &input).expect("an answer");
        Answer {
            text,
            is_error,
            json,
        }
    }

    /// Every reply of `tool` from `input` to the last page, each next call
    /// read from the reply itself by `next`.
    async fn walk(
        &mut self,
        tool: &str,
        input: Value,
        next: impl Fn(&str) -> Option<Value>,
    ) -> Vec<String> {
        let mut pages = Vec::new();
        let mut input = Some(input);
        while let Some(arguments) = input.take() {
            assert!(pages.len() < WALK_BOUND, "the walk of {tool} does not end");
            let answer = self.call(tool, arguments).await;
            assert!(!answer.is_error, "{}", answer.text);
            if let Some(call) = next(&answer.text) {
                assert_eq!(call["tool"], json!(tool), "{}", answer.text);
                input = Some(call["input"].clone());
            }
            pages.push(answer.text);
        }
        pages
    }

    async fn close(self) {
        self.runtime.close().await;
    }
}

/// A source file of two functions, [`HITS_PER_FILE`] `needle` lines in all.
fn search_source(path: &str) -> String {
    let name = path.rsplit('/').next().unwrap_or(path).replace(".rs", "");
    let half = HITS_PER_FILE / 2;
    let mut source = String::new();
    for (function, from) in [("first", 0), ("second", half)] {
        source.push_str(&format!("fn {function}_{name}() {{\n"));
        for hit in from..from + half {
            source.push_str(&format!("    needle({hit}, \"{name}\");\n"));
        }
        source.push_str("}\n");
    }
    source
}

fn next_in_json(text: &str) -> Option<Value> {
    let reply: Value = serde_json::from_str(text).expect("JSON");
    reply.get("next").cloned()
}

fn data(reply: &Value) -> &Value {
    reply.get("data").unwrap_or(&reply["results"][0]["data"])
}
/// A numbered row (`N:text`, `N-text`) as `(N, text)`, by the shared reader.
fn numbered(line: &str) -> Option<(usize, String)> {
    let row = octocode_runtime_base::response::numbered::numbered_row(line)?;
    Some((usize::try_from(row.line).ok()?, row.text.to_owned()))
}

/// The source lines of a JSON `localFetch` reply.
fn fetched_in_json(text: &str) -> Vec<(usize, String)> {
    let reply: Value = serde_json::from_str(text).expect("a JSON reply");
    let d = data(&reply);
    if let Some(text) = d["source"]["text"].as_str() {
        let first =
            usize::try_from(d["source"]["startLine"].as_u64().expect("first")).expect("line");
        return text
            .lines()
            .enumerate()
            .map(|(i, row)| (first + i, row.to_owned()))
            .collect();
    }
    let content = d["content"].as_str().expect("content");
    content
        .lines()
        .map(|line| numbered(line).expect("a numbered line"))
        .collect()
}
/// A search hit: its file, its line and the line's text.
type Hit = (String, usize, String);

/// The hits of a JSON `localSearch` reply.
fn hits_in_json(text: &str) -> Vec<Hit> {
    let reply: Value = serde_json::from_str(text).expect("a JSON reply");
    let files = data(&reply)["files"].as_array();
    let mut hits = Vec::new();
    for file in files.into_iter().flatten() {
        let path = file["path"].as_str().expect("path");
        for hit in file["matches"].as_array().into_iter().flatten() {
            // A hit string reads back as its row (`line`, `value`, tags).
            let hit = &hit
                .as_str()
                .and_then(octocode_runtime_base::response::symbol_outline::hit_row)
                .unwrap_or_else(|| hit.clone());
            let line = usize::try_from(hit["line"].as_u64().expect("line")).expect("line");
            let value = hit["value"].as_str().expect("value");
            hits.push((path.to_owned(), line, value.to_owned()));
        }
    }
    hits
}
#[tokio::test]
async fn a_file_walks_to_the_same_lines() {
    let input = || json!({"queries": [{"path": "src/big.txt"}], "responseChars": PAGE_CHARS});
    let expected: Vec<(usize, String)> = (1..=FILE_LINES).map(|n| (n, file_line(n))).collect();
    let mut json_session = Session::new();
    let pages = json_session.walk("localFetch", input(), next_in_json).await;
    assert!(pages.len() > 1, "the file takes more than one page");
    let lines: Vec<_> = pages
        .iter()
        .flat_map(|page| fetched_in_json(page))
        .collect();
    assert_eq!(lines, expected);
    json_session.close().await;
}
#[tokio::test]
async fn a_search_walks_to_the_same_hits() {
    let input = || {
        json!({"queries": [{"rgCommand": "rg -i needle src"}],
            "responseChars": PAGE_CHARS})
    };
    let mut json_session = Session::new();
    let pages = json_session
        .walk("localSearch", input(), next_in_json)
        .await;
    assert!(pages.len() > 1, "the search takes more than one page");
    let mut expected: Vec<Hit> = pages.iter().flat_map(|page| hits_in_json(page)).collect();
    json_session.close().await;
    assert_eq!(expected.len(), SEARCH_FILES.len() * HITS_PER_FILE);

    expected.sort();
    expected.dedup();
    assert_eq!(
        expected.len(),
        SEARCH_FILES.len() * HITS_PER_FILE,
        "no repeated hits"
    );
    for path in SEARCH_FILES {
        assert_eq!(
            expected.iter().filter(|(file, _, _)| file == path).count(),
            HITS_PER_FILE
        );
    }
}
/// What the output gate redacts stays redacted in the text: the renderer
/// reads the sealed outcome, never the file.
#[tokio::test]
async fn redacted_content_stays_redacted_in_text() {
    let mut session = Session::new();
    let input = json!({"queries": [{"path": "src/secret.txt"}]});
    let answer = session.call("localFetch", input).await;
    assert!(!answer.text.contains(&secret()), "{}", answer.text);
    assert!(!answer.text.contains("a1B2a1B2"), "{}", answer.text);
    // The lines around it are read, and the reply says it redacted.
    assert!(answer.text.contains("before") && answer.text.contains("after"));
    assert!(answer.text.contains("redacted"), "{}", answer.text);
    session.close().await;
}

#[tokio::test]
async fn an_inline_snippet_answers() {
    let source = format!("foo(1); bar(\"{}\")", secret());
    let row = |fields: Value| {
        let mut row = json!({"content": source, "parser": "typescript"});
        for (field, value) in fields.as_object().expect("fields") {
            row[field] = value.clone();
        }
        json!({"queries": [row]})
    };
    let mut session = Session::new();
    let tree = session
        .call("structureSearch", row(json!({"operation": "syntaxTree"})))
        .await;
    assert!(!tree.is_error, "{}", tree.text);
    assert!(tree.text.contains("call_expression"), "{}", tree.text);
    let matched = session
        .call(
            "structureSearch",
            row(json!({"operation": "match", "rule": {"pattern": "foo($A)"}})),
        )
        .await;
    assert!(!matched.is_error, "{}", matched.text);
    assert!(matched.text.contains("foo(1)"), "{}", matched.text);
    let hidden = session
        .call(
            "structureSearch",
            row(json!({
                "operation": "match",
                "rule": {"pattern": "bar($A)"},
                "includeCaptures": true
            })),
        )
        .await;
    assert!(!hidden.is_error, "{}", hidden.text);
    assert!(hidden.text.contains("bar("), "{}", hidden.text);
    for answer in [&tree, &matched, &hidden] {
        assert!(!answer.text.contains(&secret()), "{}", answer.text);
        assert!(!answer.text.contains("a1B2a1B2"), "{}", answer.text);
        assert!(!answer.json.contains("a1B2a1B2"), "{}", answer.json);
    }
    let refused = session
        .call(
            "structureSearch",
            row(json!({
                "operation": "match",
                "rule": {"pattern": "foo($A)"},
                "path": "src"
            })),
        )
        .await;
    assert!(refused.is_error, "{}", refused.text);
    assert!(
        refused.text.contains("content replaces path"),
        "{}",
        refused.text
    );
    session.close().await;
}
#[tokio::test]
async fn the_error_flag_tracks_the_outcome() {
    let calls = [
        (json!({"queries": [{"path": "src/absent.txt"}]}), true),
        (
            json!({"queries": [{"path": "src/big.txt", "notAField": 1}]}),
            true,
        ),
        (
            json!({"queries": [{"path": "src/big.txt", "ranges": [{"startLine": 1, "endLine": 2}]}]}),
            false,
        ),
    ];

    let mut session = Session::new();
    for (input, failed) in calls {
        let answer = session.call("localFetch", input).await;
        assert_eq!(answer.is_error, failed, "{}", answer.text);
        if failed {
            assert_eq!(answer.text, answer.json);
        }
    }
    session.close().await;
}
#[test]
fn no_json_for_closed_or_cancelled_sessions() {
    use octocode_contract_types::ErrorCode;
    for code in [ErrorCode::Cancelled, ErrorCode::Closed] {
        let error = || RuntimeError {
            code,
            message: "gone".to_owned(),
            payload: None,
            validation_issues: None,
        };

        let ended = reply("localFetch", Err(error()), &Value::Null);
        assert_eq!(ended.err().map(|error| error.code), Some(code));
    }
}
/// A reply renders on a pool thread, never on the reactor's own.
#[test]
fn a_reply_renders_off_the_reactor() {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .build()
        .expect("runtime");
    let (reactor, rendered) = runtime.block_on(async {
        let reactor = std::thread::current().id();
        (reactor, off_reactor(|| std::thread::current().id()).await)
    });
    assert_ne!(rendered.expect("rendered"), reactor);
}
#[tokio::test]
async fn lean_keeps_the_real_continuation_and_rejections() {
    let mut session = Session::new();
    let mut input = json!({"queries":[{"path":"src/big.txt"}],"responseChars":PAGE_CHARS});
    let mut pages = 0;
    loop {
        let answer = session.call("localFetch", input).await;
        let wire: Value = serde_json::from_str(&answer.text).expect("lean JSON");
        let canonical: Value = serde_json::from_str(&answer.json).expect("JSON");
        assert!(!answer.is_error);
        assert_eq!(wire.get("next"), canonical.get("next"));
        assert!(wire.get("data").is_some());
        pages += 1;
        assert!(pages < WALK_BOUND);
        let Some(call) = wire.get("next") else {
            break;
        };
        input = call["input"].clone();
    }
    assert!(pages > 1);
    let invalid = session
        .call(
            "localFetch",
            json!({"queries":[{"path":"x","unknownField":true}]}),
        )
        .await;
    assert!(invalid.is_error);
    assert_eq!(invalid.text, invalid.json);
    session.close().await;
}
