//! Huge inputs stay bounded by the page: a file of hundreds of thousands of
//! lines lists its deep hit on page 1 with its line, and a megabyte line
//! never floods a page.
use super::shared_rows::mount_files;
use super::*;
use crate::gh_shared::test_support::fixture_context;
use octocode_runtime_base::id::ToolId;
use octocode_runtime_base::response::read_share::published_chars;
use octocode_tools_shared::source_view::extraction::MATCH_MARGIN;
use serde_json::Value;

/// These tests judge the page a huge file gives, never how fast the machine
/// cuts it: longer than any run of them.
const NO_DEADLINE: Duration = Duration::from_secs(3600);

/// The chars `data` takes as the response stage publishes it.
fn served_chars(data: &Value) -> usize {
    let mut published = data.as_object().cloned().expect("data");
    octocode_runtime_base::response::hoist::apply_on(ToolId::GhSearchCode, &mut published);
    published_chars(&Value::Object(published)).row
}

/// `files` searched for `needle` at the automatic page: the page and its
/// window.
async fn page_of(files: &[(&str, String)]) -> (Value, usize) {
    let server = MockServer::builder().start().await;
    mount_files(&server, files).await;
    let provider = one_shot_provider(&server);
    let query: GhSearchCodeQuery =
        serde_json::from_value(json!({"owner":"a","repo":"b","keywords":["needle"]}))
            .expect("query");
    let window = octocode_runtime_base::execution::RuntimeLimits::DEFAULT.auto_page_chars;
    let out = super::super::run(
        &provider,
        &query,
        Ok(&fixture_context(NO_DEADLINE, 8 << 20)),
        &Passthrough,
        &octocode_runtime_base::policy::discovery::is_sensitive_repository_file,
        Some(window),
    )
    .await
    .expect("a page");
    (out.data, window)
}

/// The row of `src/{name}`, cut to its head when missing.
fn row<'a>(data: &'a Value, name: &str) -> &'a Value {
    data["files"]
        .as_array()
        .and_then(|rows| rows.iter().find(|row| row["path"] == format!("src/{name}")))
        .unwrap_or_else(|| {
            let text = data.to_string();
            panic!("src/{name} on page 1: {}", &text[..text.len().min(2000)])
        })
}

/// A 200,000-line file whose one hit is at line 150,000: the page fits its
/// window and lists the hit with its line on page 1.
#[tokio::test]
async fn a_file_of_200k_lines_lists_its_deep_hit_on_page_1() {
    let deep = 150_000_usize;
    let tall = (1..=200_000_usize)
        .map(|n| {
            if n == deep {
                "let x = needle;\n".to_owned()
            } else {
                "x = 0;\n".to_owned()
            }
        })
        .collect::<String>();
    let (data, window) = page_of(&[("tall.rs", tall)]).await;
    let chars = served_chars(&data);
    assert!(chars <= window, "the page fits: {chars} > {window}");
    assert_eq!(
        row(&data, "tall.rs")["matches"],
        json!([octocode_runtime_base::response::numbered::fixture_rows(
            &format!("{deep}\tlet x = needle;")
        )]),
        "the deep hit with its line"
    );
}

/// Hits in a one-megabyte line: the line is listed as windows of
/// [`MATCH_MARGIN`] bytes around its hits (two hits close together share
/// one), each stating the column of its first hit, as a localSearch hit
/// states its own, so every hit is located by its line and column on page 1
/// and the page stays within its window; the row's read walks the whole line
/// once, in byte pages.
#[tokio::test]
async fn a_megabyte_line_is_listed_as_located_windows_and_read_from_its_first_hit() {
    let mut line = "a".repeat(1 << 20);
    // Hits at these bytes: the first two share a window. They sit deep in the
    // line, and the read from the first one is a walk of several pages.
    let first = line.len() - 96 * 1024;
    let hits = [first, first + MATCH_MARGIN, line.len() - 10_000];
    for &at in &hits {
        line.replace_range(at..at + "needle".len(), "needle");
    }
    let source = format!("first line\n{line}\nlast line\n");
    let (data, window) = page_of(&[("wide.js", source)]).await;
    let chars = served_chars(&data);
    assert!(chars <= window, "the page fits: {chars} > {window}");
    let row = row(&data, "wide.js");
    let windows = row["matches"]
        .as_array()
        .expect("matches")
        .iter()
        .map(|entry| {
            let entry = entry.as_str().expect("an entry");
            let row =
                octocode_runtime_base::response::numbered::numbered_row(entry).expect("a gutter");
            let (number, rest) = (row.line.to_string(), row.text);
            let (text, column) = rest.rsplit_once(" (col ").expect("a column");
            let column: usize = column.trim_end_matches(')').parse().expect("a column");
            (number.to_owned(), column, text.to_owned())
        })
        .collect::<Vec<_>>();
    assert_eq!(windows.len(), 2, "overlapping windows join: {windows:?}");
    // The column is the window's first hit: the line is ASCII, so the window
    // starts that hit's offset in it before the column.
    let starts = windows
        .iter()
        .map(|(number, column, text)| {
            assert_eq!(number, "2", "{windows:?}");
            let first = text.find("needle").expect("a window holds its hit");
            assert!(hits.contains(&(column - 1)), "col {column} is a hit's");
            (column - 1 - first, text)
        })
        .collect::<Vec<_>>();
    for &at in &hits {
        let located = starts.iter().any(|(start, text)| {
            *start <= at
                && text
                    .get(at - start..)
                    .is_some_and(|rest| rest.starts_with("needle"))
        });
        assert!(located, "the hit at byte {at} is located: {windows:?}");
    }
    for (_, column, text) in &windows {
        assert!(
            text.len() <= 2 * MATCH_MARGIN + "needle".len() * 2 + MATCH_MARGIN,
            "a window, not the line: {} bytes at col {column}",
            text.len()
        );
    }
    // Every hit is listed: no hit line is held back.
    assert!(
        !data["partialReasons"]
            .to_string()
            .contains("hitLinesNotListed"),
        "{}",
        data["partialReasons"]
    );
    // The row's read starts at the byte of the line the first window starts
    // at and walks the rest of the line once.
    let first_window = hits[0] - MATCH_MARGIN;
    let key = row
        .get("readHits")
        .and_then(Value::as_str)
        .unwrap_or("readHits");
    let call = &data["next"][key];
    let reads = call["input"]["queries"].as_array().expect("reads");
    let read = reads
        .iter()
        .find(|read| read["path"] == "src/wide.js" && read.get("matchString").is_none())
        .unwrap_or_else(|| panic!("a whole-line read: {call}"));
    assert_eq!(
        read["ranges"],
        json!([{"startLine": 2, "endLine": 2}]),
        "{read}"
    );
    assert_eq!(
        read["readProgress"],
        json!({"unit": "bytes", "offset": first_window}),
        "{read}"
    );
    let mut query: octocode_contract_types::GhGetFileContentQuery =
        serde_json::from_value(read.clone()).expect("a read query");
    let mut walked = String::new();
    let server = MockServer::builder().start().await;
    mount_files(
        &server,
        &[("wide.js", format!("first line\n{line}\nlast line\n"))],
    )
    .await;
    let provider = one_shot_provider(&server);
    for pages in 1.. {
        assert!(pages <= 2_000, "the read ends");
        let out = crate::gh_get_file_content::run(
            &provider,
            &query,
            Ok(&fixture_context(NO_DEADLINE, 8 << 20)),
            Some(window),
            crate::gh_get_file_content::Shaping {
                security: super::shared_rows::Plain,
                context: octocode_runtime_base::execution::ExecutionContext {
                    cancellation: octocode_io::cancellation::Cancellation::new(),
                    deadline: None,
                    response_window: None,
                    github_credential: None,
                },
            },
            &octocode_runtime_base::policy::discovery::is_sensitive_repository_file,
        )
        .await
        .expect("the read runs")
        .expect("not withheld")
        .data;
        walked.push_str(out["content"].as_str().unwrap_or_default());
        let Some(next) = out.pointer("/next/nextPage/input") else {
            break;
        };
        let saved =
            octocode_runtime_base::contracts::validate_saved("ghGetFileContent", next.clone())
                .expect("an executable page");
        query = serde_json::from_value(saved["queries"][0].clone()).expect("next page");
    }
    assert!(walked.len() > 4 * window, "a walk of several pages");
    assert!(
        walked == format!("{}\n", &line[first_window..]),
        "the read is the line from its first window on, once ({} of {} bytes)",
        walked.len(),
        line.len() + 1 - first_window
    );
}
