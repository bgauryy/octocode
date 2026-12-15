//! What a read states beside its lines, each only where no other value
//! gives it: the matchString entries that matched nothing, a read none
//! matched as `status: "empty"` alone, `selectedMatchCount` only when the
//! hit rows shown do not count it, and `blocks` as declaration span strings.
use super::*;
use octocode_runtime_base::id::ToolId;

const SHA: &str = "0123456789abcdef0123456789abcdef01234567";

/// A provider whose `a/b` repository holds `source` at `path`.
async fn holding(path_name: &str, source: &str) -> (MockServer, GitHubProvider) {
    let server = MockServer::builder().start().await;
    mount_json(
        &server,
        &format!(
            "/api/v3/repos/a/b/contents/{}",
            path_name.replace('/', "%2F")
        ),
        200,
        json!({"type":"file","encoding":"base64","content":STANDARD.encode(source)}),
    )
    .await;
    let provider = mock_provider(&server, RetryPolicy::default());
    (server, provider)
}

/// The row as a caller reads it: numbered (`"<line>:"` a hit or selected
/// line, `"<line>-"` context).
fn numbered(data: &Value) -> Value {
    let mut staged = json!({"results":[{"index":0,"data":data.clone()}]});
    octocode_runtime_base::response::numbered::number_read_rows(
        ToolId::GhGetFileContent,
        &mut staged,
    );
    staged["results"][0]["data"].take()
}

/// The `"<line>:"` rows of a numbered `content`.
fn hit_rows(data: &Value) -> usize {
    data["content"]
        .as_str()
        .unwrap_or("")
        .lines()
        .filter(|row| {
            let digits = row.chars().take_while(char::is_ascii_digit).count();
            digits > 0 && row[digits..].starts_with(':')
        })
        .count()
}

/// A list `matchString` some of whose entries matched nothing names them,
/// as written and in order, in `matchNotFound`: the list replaces the
/// warning that spelled them in prose, and the row stays evidence.
#[tokio::test]
async fn a_partial_miss_names_each_entry_that_matched_nothing() {
    let source = "alpha one\nbeta two\nalpha three\n";
    let (_server, provider) = holding("a.txt", source).await;
    let entries = ["alpha", "gamma", "beta", "delta"];
    let read = run_default(
        &provider,
        json!({"owner":"a","repo":"b","path":"a.txt","ref":SHA,"matchString":entries}),
    )
    .await
    .expect("read");
    let data = &read.data;
    let missed = entries
        .iter()
        .copied()
        .filter(|entry| !source.contains(entry))
        .collect::<Vec<_>>();
    assert!(!missed.is_empty() && missed.len() < entries.len());
    assert_eq!(data["matchNotFound"], json!(missed), "{data}");
    assert_ne!(read.status, Some("empty"), "{data}");
    // No warning restates the entries the list names.
    for warning in data["warnings"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
    {
        assert!(
            missed
                .iter()
                .all(|entry| !warning.contains(&format!("\"{entry}\""))),
            "{data}"
        );
    }
    octocode_runtime_base::test_support::validate_sealed(
        "ghGetFileContent",
        &json!({"results":[{"index":0,"data":data}]}),
    )
    .expect("a partial miss satisfies the output contract");
}

/// A read no entry matched is `status: "empty"` with the file's size
/// (`totalLines`: it exists): no `matchNotFound` restating the status and
/// no empty `content`.
#[tokio::test]
async fn a_read_no_entry_matched_is_status_empty_alone() {
    let source = "one\ntwo\nthree\n";
    let (_server, provider) = holding("a.txt", source).await;
    let read = run_default(
        &provider,
        json!({"owner":"a","repo":"b","path":"a.txt","ref":SHA,"matchString":["absent","missing"]}),
    )
    .await
    .expect("read");
    let data = &read.data;
    assert_eq!(read.status, Some("empty"), "{data}");
    assert!(data.get("matchNotFound").is_none(), "{data}");
    assert!(data.get("content").is_none(), "{data}");
    assert_eq!(
        data["totalLines"].as_u64(),
        u64::try_from(source.lines().count()).ok(),
        "{data}"
    );
    octocode_runtime_base::test_support::validate_sealed(
        "ghGetFileContent",
        &json!({"results":[{"index":0,"status":"empty","data":data}]}),
    )
    .expect("an empty match row satisfies the output contract");
}

/// `selectedMatchCount` counts occurrences; the numbered `"<line>:"` rows
/// count hit lines. Where each hit line holds one occurrence and every one
/// is shown, the rows say it and the count is left out; where a line holds
/// several, the count is stated and exceeds the rows.
#[tokio::test]
async fn selected_match_count_is_stated_only_when_the_hit_rows_do_not_count_it() {
    for (source, several_on_a_line) in [
        ("a needle\nb\nc needle\nd\n", false),
        ("needle and needle\nb\nneedle\n", true),
    ] {
        let (_server, provider) = holding("a.txt", source).await;
        let read = run_default(
            &provider,
            json!({"owner":"a","repo":"b","path":"a.txt","ref":SHA,"matchString":["needle"]}),
        )
        .await
        .expect("read");
        let data = numbered(&read.data);
        let occurrences = source.matches("needle").count();
        let rows = hit_rows(&data);
        assert_eq!(
            rows,
            source
                .lines()
                .filter(|line| line.contains("needle"))
                .count(),
            "{data}"
        );
        if several_on_a_line {
            assert!(rows < occurrences);
            assert_eq!(
                data["selectedMatchCount"].as_u64(),
                u64::try_from(occurrences).ok(),
                "{data}"
            );
        } else {
            assert_eq!(rows, occurrences);
            assert!(data.get("selectedMatchCount").is_none(), "{data}");
        }
        // `view: "content"` names the default view: the same reply.
        let named = run_default(
            &provider,
            json!({"owner":"a","repo":"b","path":"a.txt","ref":SHA,"matchString":["needle"],"view":"content"}),
        )
        .await
        .expect("read");
        assert_eq!(named.data, read.data);
    }
}

/// A `block:true` read serves each declaration it widened to as one span
/// string (the outline grammar), which reads back to the block it states.
#[tokio::test]
async fn a_block_read_serves_its_blocks_as_declaration_span_strings() {
    let source = "use x;\n\n/// Helps.\nfn helper() -> u8 {\n    1\n}\n\nfn main() {\n    let v = helper();\n    println!(\"{v}\");\n}\n";
    let (_server, provider) = holding("src/main.rs", source).await;
    let read = run_default(
        &provider,
        json!({"owner":"a","repo":"b","path":"src/main.rs","ref":SHA,"matchString":["let v", "    1"],"block":true}),
    )
    .await
    .expect("read");
    let blocks = read.data["blocks"].as_array().cloned().unwrap_or_default();
    assert!(!blocks.is_empty(), "{}", read.data);
    let served = octocode_runtime_base::test_support::staged_response(
        ToolId::GhGetFileContent,
        vec![read.data.clone()],
    );
    let lines = served["results"][0]["data"]["blocks"]
        .as_array()
        .cloned()
        .unwrap_or_default();
    assert_eq!(lines.len(), blocks.len(), "{served}");
    for (block, line) in blocks.iter().zip(&lines) {
        let text = line
            .as_str()
            .unwrap_or_else(|| panic!("a span string: {served}"));
        let (depth, row) = octocode_runtime_base::response::symbol_outline::outline_row(text)
            .unwrap_or_else(|| panic!("an outline row: {text}"));
        assert_eq!(depth, 0, "{text}");
        for field in ["symbolName", "line", "endLine", "docStartLine"] {
            assert_eq!(row.get(field), block.get(field), "{field}: {text}");
        }
    }
}

/// Both ranges contain the hit, so each can contribute its side of the
/// requested context. Reversing the ranges must not hide either side.
#[tokio::test]
async fn overlapping_match_ranges_preserve_both_sides_of_context() {
    let source = "outside\none\ntwo\nneedle\nfour\nfive\noutside\n";
    let (_server, provider) = holding("a.txt", source).await;
    let left = json!({"startLine":2,"endLine":4});
    let right = json!({"startLine":4,"endLine":6});
    for ranges in [json!([left, right]), json!([right, left, right])] {
        let read = run_default(
            &provider,
            json!({"owner":"a","repo":"b","path":"a.txt","ref":SHA,"matchString":["needle"],
                "ranges":ranges,"contextLines":{"before":3,"after":3}}),
        )
        .await
        .expect("read");
        let data = numbered(&read.data);
        assert_eq!(
            data["content"], "2-one\n3-two\n4:needle\n5-four\n6-five\n",
            "{data}"
        );
        assert_eq!(data["commitSha"], SHA);
    }
}
