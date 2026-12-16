//! File inventory: compact grouped rows, file filters, page sizes and review selection.
use super::*;
use octocode_test_support::json_fixture;

fn inventory_request(fields: Value) -> HistoryItemRequest {
    patch_request(crate::gh_get_history_item::util::merge(
        json_fixture(r#"{"sections": ["files"]}"#),
        fields,
    ))
}

fn listed(name: &str, status: &str, additions: u64, deletions: u64, patch: bool) -> Value {
    let mut file = json!({"sha":"1","filename":name,"status":status,
        "additions":additions,"deletions":deletions});
    if patch {
        file["patch"] = json!("@@ -1 +1 @@");
    }
    file
}

fn inventory(files: Vec<Value>, query: &HistoryItemRequest) -> (Value, Map<String, Value>) {
    let mut row = json!({});
    let mut pagination = Map::new();
    let scope = FileScope::from_query(query).expect("valid file filter");
    shape_pr_files(
        &mut row,
        &mut pagination,
        files,
        WindowState::COMPLETE,
        query,
        false,
        scope.as_ref(),
    );
    (row, pagination)
}

/// A patch-free inventory row is one compact string; files of one
/// directory share a `{"dir/": [...]}` group so the prefix is written
/// once. Patchless reasons and rename origins survive.
#[test]
fn inventory_rows_are_compact_and_group_directory_files() {
    let mut renamed = listed("src/new.rs", "renamed", 0, 0, false);
    renamed["previous_filename"] = json!("lib/old.rs");
    let files = vec![
        listed(".eslintrc", "modified", 1, 1, true),
        listed("src/a.ts", "added", 8, 0, true),
        listed("src/checker.ts", "modified", 39_550, 39_342, false),
        renamed,
        listed("src/ui/logo.png", "added", 0, 0, false),
        listed("src/z.ts", "removed", 0, 5, true),
        listed("docs/omitted.md", "modified", 0, 0, false),
    ];
    let (row, pagination) = inventory(files, &inventory_request(json!({})));
    assert_eq!(
        row["files"],
        json_fixture(
            r#"[
                "M +1 -1 .eslintrc",
                {
                    "src/": [
                        "A +8 -0 a.ts",
                        "M +39550 -39342 !tooLarge checker.ts",
                        "R +0 -0 new.rs <- lib/old.rs",
                        "D +0 -5 z.ts"
                    ]
                },
                "A +0 -0 !binary src/ui/logo.png",
                "M !omitted docs/omitted.md"
            ]"#
        )
    );
    assert_eq!(pagination["files"]["total"], 7);
}

/// A directory appears once in a page's inventory: files of one
/// directory that a deeper directory's files separate in provider order
/// still share the one group, which sits where the directory first appears.
#[test]
fn inventory_merges_a_directory_split_by_a_deeper_directory() {
    let files = vec![
        listed("src/a.ts", "modified", 1, 1, true),
        listed("src/sub/deep.ts", "added", 2, 0, true),
        listed("src/b.ts", "modified", 1, 1, true),
        listed("src/sub/other.ts", "modified", 1, 1, true),
        listed("tail.md", "modified", 1, 1, true),
        listed("src/c.ts", "removed", 0, 5, true),
    ];
    let (row, pagination) = inventory(files, &inventory_request(json!({})));
    assert_eq!(
        row["files"],
        json_fixture(
            r#"[
                {"src/": ["M +1 -1 a.ts", "M +1 -1 b.ts", "D +0 -5 c.ts"]},
                {"src/sub/": ["A +2 -0 deep.ts", "M +1 -1 other.ts"]},
                "M +1 -1 tail.md"
            ]"#
        )
    );
    assert_eq!(pagination["files"]["total"], 6);
}

/// `include`/`fileStatus` narrow the inventory by status and path glob or
/// prefix, and together keep only files both match; totals count matches
/// only.
#[test]
fn file_filter_narrows_by_status_and_path() {
    let files = || {
        vec![
            listed("src/a.ts", "modified", 3, 1, true),
            listed("src/deep/b.ts", "added", 40, 0, true),
            listed("src/c.rs", "modified", 50, 0, true),
            listed("docs/readme.md", "modified", 9, 9, true),
            listed("src/huge.ts", "modified", 0, 0, false),
        ]
    };
    let names = |fields: Value| {
        let (row, pagination) = inventory(files(), &inventory_request(fields));
        let mut out = Vec::new();
        for item in row["files"].as_array().into_iter().flatten() {
            match item {
                Value::String(row) => out.push(row.rsplit(' ').next().unwrap_or("").to_owned()),
                Value::Object(group) => {
                    for (dir, rows) in group {
                        for row in rows.as_array().into_iter().flatten() {
                            let name = row.as_str().unwrap_or("").rsplit(' ').next().unwrap_or("");
                            out.push(format!("{dir}{name}"));
                        }
                    }
                }
                _ => {}
            }
        }
        assert_eq!(pagination["files"]["total"], out.len());
        out
    };
    // "**" spans zero or more directories; "*" stays in one segment.
    assert_eq!(
        names(json_fixture(r#"{"include": ["src/**/*.ts"]}"#)),
        ["src/a.ts", "src/huge.ts", "src/deep/b.ts"]
    );
    assert_eq!(
        names(json_fixture(r#"{"include": ["src/*.ts"]}"#)),
        ["src/a.ts", "src/huge.ts"]
    );
    assert_eq!(
        names(json_fixture(r#"{"include": ["**/*.ts"]}"#)),
        ["src/a.ts", "src/huge.ts", "src/deep/b.ts"]
    );
    assert_eq!(
        names(json_fixture(r#"{"include": ["src/deep/**", "docs/**"]}"#)),
        ["src/deep/b.ts", "docs/readme.md"]
    );
    assert_eq!(
        names(json_fixture(r#"{"fileStatus": ["added"]}"#)),
        ["src/deep/b.ts"]
    );
    assert_eq!(
        names(json_fixture(
            r#"{
                "include": ["**/*.ts"],
                "fileStatus": ["modified"]
            }"#
        )),
        ["src/a.ts", "src/huge.ts"]
    );
    let invalid = inventory_request(json_fixture(r#"{"include": ["src/[a"]}"#));
    assert!(FileScope::from_query(&invalid).is_err());
}

/// An omitted pageSize sizes a patch-free inventory to the response page
/// and a patch read to one provider batch (one continuation stream walks
/// every patch of such a PR); an explicit one may exceed a provider
/// batch only without patches.
#[test]
fn inventory_page_size_fills_the_response_page() {
    let mut query = inventory_request(json!({}));
    query.auto_page_chars = Some(50_000);
    assert_eq!(file_page_size(&query, false), 833);
    assert_eq!(file_page_size(&query, true), MAX_PER_PAGE);
    let small = inventory_request(json_fixture(r#"{"pageSize": 5}"#));
    assert_eq!(file_page_size(&small, true), 5);
    query.auto_page_chars = Some(1_000);
    assert_eq!(file_page_size(&query, false), MAX_PER_PAGE);
    let explicit = inventory_request(json_fixture(r#"{"pageSize": 1000}"#));
    assert_eq!(file_page_size(&explicit, false), 1_000);
    assert_eq!(file_page_size(&explicit, true), MAX_PER_PAGE);
    let files = (0..700)
        .map(|i| listed(&format!("d{}/f{i}.rs", i % 2), "modified", 1, 1, true))
        .collect::<Vec<_>>();
    let (row, pagination) = inventory(files, &explicit);
    // Two directories, each one group of 350 rows.
    let rows: usize = row["files"]
        .as_array()
        .into_iter()
        .flatten()
        .flat_map(|group| group.as_object().into_iter().flat_map(|g| g.values()))
        .filter_map(|rows| rows.as_array().map(Vec::len))
        .sum();
    assert_eq!(rows, 700);
    assert_eq!(row["files"].as_array().map(Vec::len), Some(2));
    assert_eq!(pagination["files"]["hasMore"], false);
}

/// The review pick names every source file by churn within
/// one budget, skipping tests, docs and lockfiles.
#[test]
fn review_selection_packs_source_files_by_churn() {
    let f = |name: &str, changed: u64| json!({"filename":name,"additions":changed,"deletions":0});
    let files = vec![
        f(".changeset/x.md", 8),
        f("pydantic/json_schema.py", 40),
        f("tests/test_counter.py", 400),
        f("pydantic/_known_annotated_metadata.py", 12),
        f("pydantic/fields.py", 90),
        f("uv.lock", 900),
        f("pyproject.toml", 2),
        f("docs/img/diagram.png", 0),
    ];
    assert_eq!(
        review_selection(&files, 15_000),
        [
            "pydantic/fields.py",
            "pydantic/json_schema.py",
            "pydantic/_known_annotated_metadata.py",
            "pyproject.toml"
        ]
    );
    // A tight budget names only the files whose patches fit whole: a lead
    // says how to read more, and every other patch stays one plain
    // `sections: ["patches"]` read away.
    // The most-changed file leads whatever its size.
    assert_eq!(
        review_selection(&files, 2_000),
        ["pydantic/fields.py", "pydantic/json_schema.py"]
    );
    assert_eq!(review_selection(&files, 100), ["pydantic/fields.py"]);
    assert!(review_selection(&[f("tests/a_test.py", 3)], 15_000).is_empty());
    // Tests named by their language's convention stay out of the review
    // pick wherever they live.
    let polyglot = vec![
        f("pkg/cmd/discussion/client/client_test.go", 3_842),
        f("pkg/cmd/discussion/create/create.go", 120),
        f("src/test/java/com/acme/WidgetTest.java", 300),
        f("src/main/java/com/acme/Latest.java", 10),
        f("spec/models/user_spec.rb", 80),
        f("app/test_api.py", 60),
    ];
    assert_eq!(
        review_selection(&polyglot, 15_000),
        [
            "pkg/cmd/discussion/create/create.go",
            "src/main/java/com/acme/Latest.java"
        ]
    );
}

/// Example programs show a change in use, as tests show it checked: the
/// pick leads with the changed library source, never an example's larger
/// diff (axum#1882: examples/testing/src/main.rs +203 -189 led the pick
/// over axum-core/src/body.rs +63 -83).
#[test]
fn review_selection_leads_with_source_over_larger_example_diffs() {
    let f = |name: &str, changed: u64| json!({"filename":name,"additions":changed,"deletions":0});
    let files = vec![
        f("examples/testing/src/main.rs", 392),
        f("example/demo/main.go", 300),
        f("axum-core/src/body.rs", 146),
        f("axum/src/serve.rs", 106),
    ];
    let pick = review_selection(&files, 15_000);
    assert_eq!(
        pick.first().map(String::as_str),
        Some("axum-core/src/body.rs")
    );
    assert!(
        pick.iter().all(|path| !path.starts_with("example")),
        "{pick:?}"
    );
}

/// The one include rule (`include_globs::tests::RULE`) over changed-file
/// paths from the repository root; a rename is kept by either of its paths.
#[test]
fn changed_file_globs_follow_the_one_include_rule_from_the_repository_root() {
    for (glob, path, kept) in crate::include_globs::tests::RULE {
        let query = inventory_request(json!({ "include": [glob] }));
        let scope = FileScope::from_query(&query)
            .expect("valid file filter")
            .expect("a scope");
        assert_eq!(
            scope.matches(&listed(path, "modified", 1, 0, true)),
            *kept,
            "{glob} on {path}"
        );
        let mut renamed = listed("elsewhere/renamed.txt", "renamed", 1, 0, true);
        renamed["previous_filename"] = json!(path);
        assert_eq!(
            scope.matches(&renamed),
            *kept,
            "{glob} on a rename from {path}"
        );
    }
}

/// Changed files are listed without their folders, so a glob that names a
/// folder (a trailing `/`) keeps the files below it instead of none. Replays
/// `include:["src/click/"]`.
#[test]
fn a_folder_glob_keeps_the_changed_files_below_it() {
    for (glob, path, kept) in [
        ("src/click/", "src/click/core.py", true),
        ("src/click/", "src/click/deep/core.py", true),
        ("/src/", "src/click/core.py", true),
        ("docs/", "docs/a.md", true),
        ("docs/", "packages/x/docs/a.md", true),
        ("src/*/", "src/click/core.py", true),
        ("src/click/", "src/clicker/core.py", false),
        ("src/click/", "other/src/click/core.py", false),
        ("docs/", "docs", false),
        ("/", "a.md", false),
    ] {
        let query = inventory_request(json!({ "include": [glob] }));
        let scope = FileScope::from_query(&query)
            .expect("valid file filter")
            .expect("a scope");
        assert_eq!(
            scope.matches(&listed(path, "modified", 1, 0, true)),
            kept,
            "{glob} on {path}"
        );
    }
}

/// The review pick names every qualifying file its `include` lead can
/// carry: the contract's `include` bound, not a fixed count of its own.
#[test]
fn review_selection_names_every_file_the_include_bound_admits() {
    let max =
        octocode_runtime_base::contracts::query_limits::gh_get_history_item::INCLUDE_MAX_ITEMS;
    let files = (0..max + 20)
        .map(|n| json!({"filename": format!("src/f{n:03}.rs"), "additions": 1, "deletions": 0}))
        .collect::<Vec<_>>();
    assert_eq!(review_selection(&files[..40], 1_000_000).len(), 40);
    assert_eq!(review_selection(&files, 1_000_000).len(), max);
}
