//! What a page's cut rows leave to reads: every cut row's read rides one
//! `readHits` call (as many reads as one ghGetFileContent call takes), and
//! with several keywords a cut row lists the lines holding every keyword
//! before any holding only some. Walking the page's lines and its reads
//! rebuilds the whole page's lines exactly once
//! (docs/TOOL_DATA_CONTRACT.md#executable-continuations).
use super::shared_rows::{Plain, mount_files, row};
use super::*;
use octocode_engine::json_size::utf16_units;
use octocode_runtime_base::id::ToolId;
use octocode_runtime_base::response::numbered::numbered_row;
use octocode_runtime_base::response::read_share::published_chars;
use octocode_runtime_base::response::result::{ToolData, rows_per_call};
use serde_json::Value;
use std::collections::BTreeSet;

/// One listed line: its file, number and text.
type Line = (String, u64, String);

/// Every line the page's rows list, in page order.
fn listed_lines(data: &Value) -> Vec<Line> {
    data["files"]
        .as_array()
        .into_iter()
        .flatten()
        .flat_map(|row| {
            let path = row["path"].as_str().unwrap_or_default().to_owned();
            row["matches"]
                .as_array()
                .cloned()
                .unwrap_or_default()
                .into_iter()
                .filter_map(move |entry| {
                    let row = numbered_row(entry.as_str()?)?;
                    Some((path.clone(), row.line, row.text.to_owned()))
                })
        })
        .collect()
}

/// Whether a row is cut: it states the hits its listed rows leave out.
fn is_cut(row: &Value) -> bool {
    row.get("matchedLines").is_some()
}

/// A row's hit lines: its listed `"<line>:"` rows and the hits it leaves out
/// (`matchedLines`).
pub(super) fn hit_count(row: &Value) -> usize {
    let listed = row["matches"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|entry| numbered_row(entry.as_str()?))
        .filter(|line| line.mark == octocode_runtime_base::response::numbered::Mark::Selected)
        .count();
    listed + row["matchedLines"].as_array().map_or(0, Vec::len)
}

/// The page's `readHits` calls, in key order.
fn read_calls(data: &Value) -> Vec<Value> {
    data["next"]
        .as_object()
        .into_iter()
        .flatten()
        .filter(|(name, _)| name.starts_with("readHits"))
        .map(|(_, call)| call.clone())
        .collect()
}

/// Every hit line (one holding a keyword of `keywords`) the page's
/// `readHits` reads list, each read walked through ghGetFileContent at
/// `window` to its last page.
async fn read_hits(
    provider: &octocode_github::GitHubProvider,
    data: &Value,
    window: usize,
    keywords: &[&str],
) -> Vec<Line> {
    let context = default_context();
    let withholds = &octocode_runtime_base::policy::discovery::is_sensitive_repository_file;
    let mut lines = Vec::new();
    for call in read_calls(data) {
        assert_eq!(call["tool"], "ghGetFileContent", "{call}");
        let input = octocode_runtime_base::contracts::validate_saved(
            "ghGetFileContent",
            call["input"].clone(),
        )
        .unwrap_or_else(|error| panic!("an executable read: {error:?}: {call}"));
        for row in input["queries"].as_array().expect("queries") {
            let path = row["path"].as_str().expect("path").to_owned();
            let mut read: octocode_contract_types::GhGetFileContentQuery =
                serde_json::from_value(row.clone()).expect("a read query");
            for pages in 1.. {
                assert!(pages <= 50, "the read ends");
                let out = crate::gh_get_file_content::run(
                    provider,
                    &read,
                    Ok(&context),
                    Some(window),
                    crate::gh_get_file_content::Shaping {
                        security: Plain,
                        context: octocode_runtime_base::execution::ExecutionContext {
                            cancellation: octocode_io::cancellation::Cancellation::new(),
                            deadline: None,
                            response_window: None,
                            github_credential: None,
                        },
                    },
                    withholds,
                )
                .await
                .expect("the read runs")
                .expect("not withheld")
                .data;
                let numbers = out["sourceLineRanges"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .flat_map(|range| {
                        let line = range["line"].as_u64().expect("range line");
                        line..=range["endLine"].as_u64().unwrap_or(line)
                    });
                let text = out["content"].as_str().unwrap_or_default();
                // Windows of separate ranges are joined by an omission
                // marker, which numbers no source line.
                let rows = text.lines().filter(|row| {
                    !octocode_runtime_base::response::numbered::is_separator(&format!("{row}\n"))
                });
                lines.extend(
                    numbers
                        .zip(rows)
                        .filter(|(_, line)| keywords.iter().any(|keyword| line.contains(keyword)))
                        .map(|(number, line)| (path.clone(), number, line.to_owned())),
                );
                let Some(next) = out.pointer("/next/nextPage/input") else {
                    break;
                };
                let saved = octocode_runtime_base::contracts::validate_saved(
                    "ghGetFileContent",
                    next.clone(),
                )
                .expect("an executable page");
                read = serde_json::from_value(saved["queries"][0].clone()).expect("next page");
            }
        }
    }
    lines
}

/// `a/b` searched for `keywords`, at `window` (`None`: every row whole).
async fn search(
    provider: &octocode_github::GitHubProvider,
    keywords: &[&str],
    window: Option<usize>,
) -> ToolData {
    let query: GhSearchCodeQuery =
        serde_json::from_value(json!({"owner":"a","repo":"b","keywords":keywords})).expect("query");
    let context = default_context();
    let withholds = &octocode_runtime_base::policy::discovery::is_sensitive_repository_file;
    super::super::run(
        provider,
        &query,
        Ok(&context),
        &Passthrough,
        withholds,
        window,
    )
    .await
    .expect("a page")
}

/// `rebuilt` lists exactly the lines of `expected` (sorted), each once: a
/// failure names the lines missing and those listed again.
fn assert_once(mut rebuilt: Vec<Line>, expected: &[Line], label: &str) {
    rebuilt.sort();
    if rebuilt == expected {
        return;
    }
    let missing = expected
        .iter()
        .filter(|line| !rebuilt.contains(line))
        .map(|(path, number, _)| format!("{path}:{number}"))
        .collect::<Vec<_>>();
    let again = rebuilt
        .windows(2)
        .filter(|pair| pair[0] == pair[1])
        .map(|pair| format!("{}:{}", pair[0].0, pair[0].1))
        .collect::<Vec<_>>();
    let extra = rebuilt
        .iter()
        .filter(|line| !expected.contains(line))
        .map(|(path, number, _)| format!("{path}:{number}"))
        .collect::<Vec<_>>();
    panic!("{label}: every line, once: missing {missing:?}, again {again:?}, extra {extra:?}");
}

/// The chars `data` takes as the response stage publishes it.
fn served_chars(data: &Value) -> usize {
    let mut published = data.as_object().cloned().expect("data");
    octocode_runtime_base::response::hoist::apply_on(ToolId::GhSearchCode, &mut published);
    published_chars(&Value::Object(published)).row
}

/// Every cut row's read rides one `readHits` call: a page offers one call a
/// ghGetFileContent call's worth of cut rows, and walking the page's lines
/// with its reads lists every line of the whole page once.
#[tokio::test]
async fn one_read_holds_every_cut_rows_unlisted_hits() {
    let per_call = rows_per_call(ToolId::GhGetFileContent);
    let hits = 60_u64;
    for busy in [3, per_call + 2] {
        let files = (0..busy)
            .map(|file| {
                let body = (1..=hits)
                    .map(|n| {
                        format!("let value_{n} = needle({n}); // file {file}, a long enough padding line\n")
                    })
                    .collect::<String>();
                (format!("busy{file}.rs"), body)
            })
            .collect::<Vec<_>>();
        let files = files
            .iter()
            .map(|(name, body)| (name.as_str(), body.clone()))
            .collect::<Vec<_>>();
        let server = MockServer::builder().start().await;
        mount_files(&server, &files).await;
        let provider = one_shot_provider(&server);
        let whole = search(&provider, &["needle"], None).await;
        let mut expected = listed_lines(&whole.data);
        expected.sort();
        assert_eq!(expected.len() as u64, busy as u64 * hits, "{}", whole.data);
        let window = served_chars(&whole.data) / 3;
        let out = search(&provider, &["needle"], Some(window)).await;
        let data = &out.data;
        assert!(!out.diagnostics.continues_page, "one part: {data}");
        let cut = data["files"]
            .as_array()
            .into_iter()
            .flatten()
            .filter(|row| is_cut(row))
            .count();
        assert!(cut >= 2, "{busy} files: {cut} cut: {data}");
        assert_eq!(
            read_calls(data).len(),
            cut.div_ceil(per_call),
            "{busy} files, {cut} cut: one read call per {per_call} cut rows: {data}"
        );
        let mut rebuilt = listed_lines(data);
        rebuilt.extend(read_hits(&provider, data, window, &["needle"]).await);
        assert_once(rebuilt, &expected, &format!("{busy} files"));
        let chars = served_chars(data);
        assert!(chars <= window, "the page fits: {chars} > {window}");
    }
}

/// With several keywords, a cut row lists the lines holding every keyword
/// first: one holding only some is listed only once every line holding all
/// of them is, and the rest is its read. Walking the page's lines and reads
/// lists every line of the whole page once.
#[tokio::test]
async fn and_keywords_list_lines_holding_every_term_first() {
    let keywords = ["alpha", "beta"];
    let every = |text: &str| keywords.iter().all(|keyword| text.contains(keyword));
    let busy = (1..=100_u64)
        .map(|n| match n {
            n if n % 20 == 5 => {
                format!("let both_{n} = alpha(beta({n})); // a long enough line of padding text\n")
            }
            n if n % 2 == 1 => {
                format!("let one_{n} = alpha({n}); // a long enough line of padding text here\n")
            }
            n => format!("let one_{n} = beta({n}); // a long enough line of padding text here\n"),
        })
        .collect::<String>();
    let files = [
        ("busy.rs", busy),
        ("calm.rs", "fn alpha() { beta() }\n".to_owned()),
    ];
    let server = MockServer::builder().start().await;
    mount_files(&server, &files).await;
    let provider = one_shot_provider(&server);
    let whole = search(&provider, &keywords, None).await;
    let mut expected = listed_lines(&whole.data);
    expected.sort();
    let all_every = expected
        .iter()
        .filter(|(path, _, text)| path == "src/busy.rs" && every(text))
        .map(|(_, line, _)| *line)
        .collect::<BTreeSet<_>>();
    assert_eq!(all_every.len(), 5, "{}", whole.data);
    let whole_chars = served_chars(&whole.data);
    for part in [2, 4, 8] {
        let window = whole_chars / part;
        let out = search(&provider, &keywords, Some(window)).await;
        let data = &out.data;
        assert!(
            !out.diagnostics.continues_page,
            "1/{part}: one part: {data}"
        );
        let busy = row(data, "busy.rs");
        assert_eq!(hit_count(busy), 100, "1/{part}: cut: {busy}");
        let listed = listed_lines(&json!({"files": [busy]}));
        let shown_every = listed
            .iter()
            .filter(|(_, _, text)| every(text))
            .map(|(_, line, _)| *line)
            .collect::<BTreeSet<_>>();
        assert!(
            !shown_every.is_empty(),
            "1/{part}: lists a line holding every keyword: {busy}"
        );
        if listed.iter().any(|(_, _, text)| !every(text)) {
            assert_eq!(
                shown_every, all_every,
                "1/{part}: a line holding some keywords is listed only after every line holding all: {busy}"
            );
        }
        let mut rebuilt = listed_lines(data);
        rebuilt.extend(read_hits(&provider, data, window, &keywords).await);
        assert_once(rebuilt, &expected, &format!("1/{part}"));
        let chars = served_chars(data);
        assert!(
            chars <= window,
            "1/{part}: the page fits: {chars} > {window}"
        );
    }
}

/// A cut row states every hit's line number once, listed or left to
/// `readHits`: its `"<line>:"` rows and `matchedLines` (the hits no listed
/// row carries) are every hit, so the numbers are visible without a call
/// (stored sessions: 0 of 314 `readHits` calls were followed), and no
/// `matchCount` restates how many there are.
#[tokio::test]
async fn a_cut_row_states_every_hit_line_number() {
    let hits = 60_u64;
    let files = (0..3)
        .map(|file| {
            let body = (1..=hits)
                .map(|n| match n % 3 {
                    0 => format!(
                        "let value_{n} = needle({n}); // file {file}, a long enough padding line\n"
                    ),
                    _ => format!(
                        "let other_{n} = calm({n}); // file {file}, a long enough padding line\n"
                    ),
                })
                .collect::<String>();
            (format!("busy{file}.rs"), body)
        })
        .collect::<Vec<_>>();
    let files = files
        .iter()
        .map(|(name, body)| (name.as_str(), body.clone()))
        .collect::<Vec<_>>();
    let server = MockServer::builder().start().await;
    mount_files(&server, &files).await;
    let provider = one_shot_provider(&server);
    let whole = search(&provider, &["needle"], None).await;
    let window = served_chars(&whole.data) / 3;
    let out = search(&provider, &["needle"], Some(window)).await;
    let every_hit = (1..=hits).filter(|n| n % 3 == 0).collect::<Vec<_>>();
    let mut cut = 0;
    for row in out.data["files"].as_array().expect("files") {
        assert!(row.get("matchCount").is_none(), "{row}");
        let listed = row["matches"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|entry| numbered_row(entry.as_str()?))
            .filter(|line| line.mark == octocode_runtime_base::response::numbered::Mark::Selected)
            .map(|line| line.line)
            .collect::<Vec<_>>();
        let unlisted = row["matchedLines"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(Value::as_u64)
            .collect::<Vec<_>>();
        if listed.len() == every_hit.len() {
            assert!(unlisted.is_empty(), "a whole row repeats no hit: {row}");
            continue;
        }
        cut += 1;
        assert!(
            listed.iter().all(|line| !unlisted.contains(line)),
            "each hit once: {row}"
        );
        let mut every = listed.into_iter().chain(unlisted).collect::<Vec<_>>();
        every.sort_unstable();
        assert_eq!(every, every_hit, "{row}");
    }
    assert!(cut >= 1, "a cut row: {}", out.data);
    let chars = served_chars(&out.data);
    assert!(chars <= window, "the page fits: {chars} > {window}");
}

/// The chars the reply holding `data` as its one row takes as published:
/// the row's data and the response envelope around it, the measure a
/// page's window bounds.
fn reply_chars(data: &Value) -> usize {
    let frame = octocode_runtime_base::response::rows::envelope(
        ToolId::GhSearchCode,
        vec![octocode_runtime_base::response::rows::result_row(
            0,
            json!({}),
            None,
        )],
    );
    // The empty `{}` data the row's own replaces.
    served_chars(data) + utf16_units(&frame).unwrap_or(0) - 2
}

/// A page whose rows are cut spends its room on hit lines before leaving
/// them to reads: once every row is cut to fit, the room the page leaves
/// unused is less than one more listed line takes (2026-12-04: a page used
/// 5,192 of 8,000 chars, each of its 22 files listing one of its hit lines).
/// The `readHits` calls each hold several rows' reads, so a cut row is
/// priced its share of a call, not a call of its own.
#[tokio::test]
async fn a_cut_page_spends_its_room_on_hit_lines() {
    let hits = 40_u64;
    let line = |file: usize, n: u64| {
        format!(
            "let value_{n:03} = needle({n:03}); // file {file:02}, a long enough padding line\n"
        )
    };
    let files = (0..12)
        .map(|file| {
            let body = (1..=hits).map(|n| line(file, n)).collect::<String>();
            (format!("busy{file:02}.rs"), body)
        })
        .collect::<Vec<_>>();
    let files = files
        .iter()
        .map(|(name, body)| (name.as_str(), body.clone()))
        .collect::<Vec<_>>();
    let server = MockServer::builder().start().await;
    mount_files(&server, &files).await;
    let provider = one_shot_provider(&server);
    let whole = search(&provider, &["needle"], None).await;
    let mut expected = listed_lines(&whole.data);
    expected.sort();
    let whole_chars = served_chars(&whole.data);
    // One listed entry: its numbered row, its quotes and comma.
    let entry = utf16_units(&json!(
        octocode_runtime_base::response::numbered::fixture_rows(&format!(
            "{hits}\t{}",
            line(0, hits)
        ))
    ))
    .unwrap_or(0)
        + 1;
    for part in [3, 5, 8] {
        let window = whole_chars / part;
        let out = search(&provider, &["needle"], Some(window)).await;
        let data = &out.data;
        assert!(
            !out.diagnostics.continues_page,
            "1/{part}: one part: {data}"
        );
        assert!(
            data["files"]
                .as_array()
                .is_some_and(|rows| rows.iter().any(is_cut)),
            "1/{part}: a cut row: {data}"
        );
        let chars = reply_chars(data);
        assert!(
            chars <= window,
            "1/{part}: the reply fits: {chars} > {window}"
        );
        assert!(
            window - chars < entry,
            "1/{part}: {} chars unused, room for another line of {entry}: {data}",
            window - chars
        );
        let mut rebuilt = listed_lines(data);
        rebuilt.extend(read_hits(&provider, data, window, &["needle"]).await);
        assert_once(rebuilt, &expected, &format!("1/{part}"));
    }
}

/// A page whose reads ride several `readHits` calls names on each row with
/// a read the call that holds it (`readHits`: that call's `next` key), so
/// the read of one file is found without counting rows; a page of one call
/// names none (its one call holds every read).
#[tokio::test]
async fn each_row_names_the_read_call_that_holds_it() {
    let per_call = rows_per_call(ToolId::GhGetFileContent);
    let hits = 60_u64;
    for busy in [3, per_call + 2] {
        let files = (0..busy)
            .map(|file| {
                let body = (1..=hits)
                    .map(|n| {
                        format!("let value_{n} = needle({n}); // file {file}, a long enough padding line\n")
                    })
                    .collect::<String>();
                (format!("busy{file}.rs"), body)
            })
            .collect::<Vec<_>>();
        let files = files
            .iter()
            .map(|(name, body)| (name.as_str(), body.clone()))
            .collect::<Vec<_>>();
        let server = MockServer::builder().start().await;
        mount_files(&server, &files).await;
        let provider = one_shot_provider(&server);
        let whole = search(&provider, &["needle"], None).await;
        let window = served_chars(&whole.data) / 3;
        let out = search(&provider, &["needle"], Some(window)).await;
        let data = &out.data;
        let calls = read_calls(data).len();
        for row in data["files"].as_array().expect("files") {
            let named = row.get("readHits");
            if !is_cut(row) || calls < 2 {
                assert!(named.is_none(), "{busy} files, {calls} calls: {row}");
                continue;
            }
            let key = named
                .and_then(Value::as_str)
                .expect("the row names its call");
            let call = &data["next"][key];
            let paths = call["input"]["queries"]
                .as_array()
                .into_iter()
                .flatten()
                .map(|read| read["path"].clone())
                .collect::<Vec<_>>();
            assert!(
                paths.contains(&row["path"]),
                "{key} reads {}: {call}",
                row["path"]
            );
        }
        let chars = served_chars(data);
        assert!(chars <= window, "the page fits: {chars} > {window}");
    }
}
