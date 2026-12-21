//! Per-file summaries: unfinished patch pages open with one, a page whose patches fit has none.
use super::*;
use octocode_test_support::json_fixture;

/// A patch-reading page that does not fit one response lists every file
/// of the page first: status, change counts, hunks, and why a file has
/// no patch. A page that fits shows the patches alone.
#[test]
fn unfinished_patch_pages_open_with_a_per_file_summary() {
    let files = vec![
        json_fixture(
            r#"{
                "filename": "src/a.rs",
                "status": "modified",
                "additions": 2,
                "deletions": 1,
                "sha": "1",
                "patch": "@@ -1,2 +1,3 @@ fn a\n x\n+y\n@@ -9 +10 @@\n-p\n+q"
            }"#,
        ),
        json_fixture(
            r#"{
                "filename": "src/b.rs",
                "status": "added",
                "additions": 900,
                "deletions": 0,
                "sha": "2"
            }"#,
        ),
        json_fixture(
            r#"{
                "filename": "README.md",
                "status": "renamed",
                "additions": 1,
                "deletions": 0,
                "sha": "3",
                "previous_filename": "OLD.md",
                "patch": "@@ -1 +1,2 @@\n x\n+y"
            }"#,
        ),
    ];
    let summary = |fields: Value, budget: Option<usize>| {
        let mut row = json!({});
        let mut pagination = Map::new();
        let mut query = patch_request(fields);
        query.auto_page_chars = budget;
        shape_pr_files(
            &mut row,
            &mut pagination,
            files.clone(),
            WindowState::COMPLETE,
            &query,
            true,
            None,
        );
        row.get("fileSummary").cloned()
    };
    // The first hunk lacks one context line despite matching the change totals.
    assert_eq!(
        summary(json!({}), Some(50)),
        Some(json_fixture(
            r#"[
                "M +2 -1 2 hunks !truncated src/a.rs",
                "A +900 -0 !tooLarge src/b.rs",
                "R +1 -0 1 hunk README.md <- OLD.md"
            ]"#
        ))
    );
    assert_eq!(summary(json!({}), None), None);
    // A continuation window does not repeat it.
    assert_eq!(summary(json_fixture(r#"{"offset": 5}"#), Some(50)), None);
}

/// A file row beside the page's `fileSummary` states its patch, not its
/// status or change counts again: the summary row for its path holds them.
#[test]
fn a_summarized_page_states_status_and_counts_once() {
    let files = vec![
        json!({"filename":"src/a.rs","status":"modified","additions":2,"deletions":1,"sha":"1",
               "patch":"@@ -1,2 +1,3 @@ fn a\n x\n+y\n@@ -9 +10 @@\n-p\n+q"}),
        json!({"filename":"src/c.rs","status":"added","additions":1,"deletions":0,"sha":"2",
               "patch":"@@ -0,0 +1 @@\n+z"}),
    ];
    let mut query = patch_request(json!({}));
    query.auto_page_chars = Some(50);
    let mut row = json!({});
    let mut pagination = Map::new();
    shape_pr_files(
        &mut row,
        &mut pagination,
        files,
        WindowState::COMPLETE,
        &query,
        true,
        None,
    );
    assert!(row.get("fileSummary").is_some(), "{row}");
    let shown = row["files"].as_array().expect("file rows");
    assert!(!shown.is_empty(), "{row}");
    for file in shown {
        assert!(file.get("path").is_some(), "{file}");
        for repeated in ["status", "additions", "deletions", "change"] {
            assert!(
                file.get(repeated).is_none(),
                "{repeated} repeats the summary: {row}"
            );
        }
    }
}

/// A file can start several windows after its change and rename were
/// listed. Keep every patch segment at its path, with one inventory for
/// the entire file page, including unambiguous rename evidence.
#[test]
fn summarized_patch_walk_keeps_each_change_once() {
    let files = vec![
        json!({"filename":"first.rs","status":"added","additions":1,"deletions":0,
               "patch":format!("@@ -0,0 +1 @@\n+{}", "a".repeat(300))}),
        json!({"filename":"last.rs","status":"renamed","previous_filename":"old.rs",
               "additions":1,"deletions":1,"patch":"@@ -1 +1 @@\n-old\n+new"}),
    ];
    let mut joined = HashMap::<String, String>::new();
    let mut fields = json!({"sections":["files","patches"]});
    loop {
        let mut row = json!({});
        let mut pagination = Map::new();
        let query = with_budget(patch_request(fields.clone()), 180);
        shape_pr_files(
            &mut row,
            &mut pagination,
            files.clone(),
            WindowState::COMPLETE,
            &query,
            true,
            None,
        );
        if fields.get("offset").is_none() {
            assert_eq!(
                row["fileSummary"],
                json!([
                    "A +1 -0 1 hunk first.rs",
                    "R +1 -1 1 hunk last.rs <- old.rs"
                ]),
                "{row}"
            );
        } else {
            assert!(row.get("fileSummary").is_none(), "{row}");
        }
        for file in row["files"].as_array().expect("patch rows") {
            assert!(file.get("change").is_none(), "{row}");
            assert!(file.get("previousPath").is_none(), "{row}");
            joined
                .entry(file["path"].as_str().unwrap().to_owned())
                .or_default()
                .push_str(file["patch"].as_str().unwrap());
        }
        let span = &pagination["patches"];
        if span["hasMore"] != true {
            break;
        }
        fields["offset"] = span["nextOffset"].clone();
        assert!(fields["offset"].as_u64() > span["offset"].as_u64());
    }
    assert_eq!(
        joined["first.rs"],
        format!("@@ -0,0 +1 @@\n1 +{}", "a".repeat(300))
    );
    assert_eq!(joined["last.rs"], "@@ -1 +1 @@\n1 -old\n1 +new");
}

/// A continuation can fit both remaining rows exactly. Charging again for
/// their changes would force an unnecessary third request.
#[test]
fn summarized_patch_walk_budgets_only_the_published_headers() {
    let files = vec![file("a.rs", "a"), file("b.rs", "b"), file("c.rs", "c")];
    let expected = json!([{"path":"b.rs","patch":"b"}, {"path":"c.rs","patch":"c"}]);
    let budget = expected
        .as_array()
        .unwrap()
        .iter()
        .map(|file| octocode_engine::json_size::utf16_units(file).unwrap() + 1)
        .sum();
    let query = with_budget(
        patch_request(json!({"sections":["patches"],"offset":1})),
        budget,
    );
    let mut row = json!({});
    let mut pagination = Map::new();
    shape_pr_files(
        &mut row,
        &mut pagination,
        files,
        WindowState::COMPLETE,
        &query,
        true,
        None,
    );
    assert_eq!(pagination["patches"]["hasMore"], false, "{row}");
    assert_eq!(row["files"], expected);
}

/// (PR microsoft/TypeScript#51387 file page 6 at a 40k page): a
/// first window lists every patch-less file of its page (`omitted`,
/// `tooLarge`, binary) as a metadata row beside the summary. Those rows
/// come out of the patch window too, so the row still fits one response
/// page; before, 61 such rows pushed a 40k page to 42.6k and the
/// response fell back to text windows that hide the structured rows.
#[test]
fn first_window_reserves_patchless_rows_and_summary() {
    let page = 40_000;
    let mut files = (0..90)
        .map(|i| {
            json!({"filename":format!("src/testRunner/unittests/tsserver/someLongDirectory/file{i:03}.ts"),
                   "status":"modified","additions":0,"deletions":0,"sha":"1"})
        })
        .collect::<Vec<_>>();
    files.extend((0..4).map(|i| {
        // Distinct patches: an identical one is delivered once.
        let patch = format!("@@ -1,900 +1,900 @@\n{}", format!("-old line {i} of code here\n+new line {i} of code here\n").repeat(450));
        json!({"filename":format!("src/big{i}.ts"),"status":"modified","additions":450,"deletions":450,"sha":"2","patch":patch})
    }));
    let mut query = patch_request(json!({}));
    query.auto_page_chars = Some(page);
    let mut row = json!({});
    let mut pagination = Map::new();
    shape_pr_files(
        &mut row,
        &mut pagination,
        files,
        WindowState::COMPLETE,
        &query,
        true,
        None,
    );
    assert!(row.get("fileSummary").is_some(), "{row}");
    assert!(pagination.contains_key("patches"), "the patches continue");
    // The section, as it publishes (escaped), fits the page; the rest of the
    // row (identity, pagination, continuation, warnings) is measured where
    // the row is built ([`super::super::window::fit_patches`]) and cuts the
    // window again when the row outgrows its share.
    let chars = octocode_engine::json_size::utf16_units(&row).unwrap_or(0);
    assert!(
        chars <= page,
        "row {chars} chars on a {page} page: summary {}, files {}",
        octocode_engine::json_size::utf16_units(&row["fileSummary"]).unwrap_or(0),
        octocode_engine::json_size::utf16_units(&row["files"]).unwrap_or(0)
    );
}

/// A page whose patches all fit lists them alone, even when more file
/// pages follow: a summary would only repeat `files[]`.
#[test]
fn a_page_whose_patches_fit_has_no_summary_beside_later_pages() {
    let files = vec![
        json_fixture(
            r#"{
                "filename": "src/a.rs",
                "status": "modified",
                "additions": 1,
                "deletions": 1,
                "sha": "1",
                "patch": "@@ -1 +1 @@\n-x\n+y"
            }"#,
        ),
        json_fixture(
            r#"{
                "filename": "src/b.rs",
                "status": "modified",
                "additions": 1,
                "deletions": 1,
                "sha": "2",
                "patch": "@@ -1 +1 @@\n-p\n+q"
            }"#,
        ),
    ];
    let mut row = json!({});
    let mut pagination = Map::new();
    shape_pr_files(
        &mut row,
        &mut pagination,
        files,
        WindowState::COMPLETE,
        &patch_request(json_fixture(r#"{"pageSize": 1}"#)),
        true,
        None,
    );
    assert_eq!(pagination["files"]["hasMore"], true, "{pagination:?}");
    assert!(row.get("fileSummary").is_none(), "{row}");
    assert_eq!(row["files"][0]["path"], "src/a.rs", "{row}");
}
