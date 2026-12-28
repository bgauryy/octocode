//! Provider-backed tests of the GitHub search tools (ghSearchCode,
//! ghSearchRepo, ghStructure) against one mock server, plus the shared
//! paging helpers.
use super::*;
use octocode_contract_types::GhSearchCodeQuery;
use octocode_runtime_base::id::ToolId;
use octocode_test_support::json_fixture;
use serde_json::json;

#[test]
fn search_window_is_rejected_past_the_thousandth_result() {
    assert!(SearchWindow::PageStart.reject(11, 100).is_err());
    assert!(SearchWindow::PageStart.reject(10, 100).is_ok());
}

/// Repository, issue and commit search serve a page whose first result is
/// inside the cap (page 34 at 30 a page reaches result 1,020); code search
/// only a page whose last result is (page 333 at 3 a page, 999 results).
#[test]
fn each_search_window_reaches_its_own_last_page() {
    let start = SearchWindow::PageStart;
    assert_eq!(start.last_page(30), 34);
    assert!(start.reject(34, 30).is_ok());
    let past = start.reject(35, 30).expect_err("past the window");
    assert_eq!(
        past.message.as_ref(),
        "Page 35 is past GitHub's search window: at 30 per page, page 34 is the last, reaching the first 1020 results."
    );
    let reach = start.reach(12_599, 30);
    assert_eq!((reach.total, reach.pages, reach.capped), (1020, 34, true));
    let end = SearchWindow::PageEnd;
    assert_eq!(end.last_page(3), 333);
    assert!(end.reject(333, 3).is_ok());
    assert!(end.reject(334, 3).is_err());
    let reach = end.reach(1000, 3);
    assert_eq!((reach.total, reach.pages, reach.capped), (999, 333, true));
    let reach = end.reach(150, 20);
    assert_eq!((reach.total, reach.pages, reach.capped), (150, 8, false));
    assert_eq!(end.last_page(100), 10);
}

#[test]
fn incomplete_and_cap_are_losslessly_typed() {
    let query =
        serde_json::from_str::<GhSearchCodeQuery>(r#"{"owner":"o","keywords":["x"],"page":10}"#)
            .expect("GitHub search test data should be valid");
    let mut value = json_fixture(r#"{"pagination": {"hasMore": false}}"#);
    apply_partial(
        &mut value,
        &query,
        &SearchCompleteness {
            tool: ToolId::GhSearchCode,
            matched: 5_000,
            reachable: 1_000,
            incomplete: true,
            page: 10,
            has_more: false,
            subject: "code",
        },
    );
    assert_eq!(value["terminalLimit"], true);
    // The count the page states stops at the cap, and says so.
    assert_eq!(value["pagination"]["countScope"], "capped", "{value}");
    // `partialReasons` names the cap and `pagination.total` its size: no
    // `providerLimit` restates them.
    assert!(value.get("providerLimit").is_none(), "{value}");
    assert_eq!(
        value["partialReasons"],
        json_fixture(r#"["providerResultCap", "providerIncompleteResults"]"#)
    );
    assert_eq!(value["calls"]["retry"]["input"]["queries"][0]["page"], 10);
}

/// A capped search page's own warning states the match count and the
/// reach beside the `providerResultCap` code, on a continuing page or the
/// last reachable one, and no response says what the code means.
#[test]
fn a_capped_search_page_states_the_cap_once() {
    let query = serde_json::from_str::<GhSearchCodeQuery>(r#"{"owner":"o","keywords":["x"]}"#)
        .expect("GitHub search test data should be valid");
    for has_more in [true, false] {
        let mut value = json!({"pagination":{"hasMore":has_more}});
        apply_partial(
            &mut value,
            &query,
            &SearchCompleteness {
                tool: ToolId::GhSearchCode,
                matched: 5_000,
                reachable: 1_000,
                incomplete: false,
                page: 1,
                has_more,
                subject: "code",
            },
        );
        let mut staged = json!({"results": [{"index": 0, "data": value}]});
        octocode_runtime_base::response::notices::place(&mut staged, "results");
        octocode_runtime_base::test_support::checks::assert_no_reason_meaning(&staged);
        let warnings = staged["results"][0]["data"]["warnings"]
            .as_array()
            .cloned()
            .unwrap_or_default();
        assert_eq!(warnings.len(), 1, "hasMore {has_more}: {staged}");
        assert!(
            warnings[0].as_str().is_some_and(|w| w.contains("5000")),
            "the page states GitHub's count: {staged}"
        );
    }
}

/// A repository that did not resolve: every search tool's repair is the
/// shared name search, the owner's listing when the owner is known, and the
/// one hint those calls do not state: confirm the owner. The message
/// names the repository when the owner is known.
#[test]
fn a_missing_repository_repair_labels_its_name_search() {
    let missing = || {
        GhFailure::new(
            octocode_github::ProviderError::new(
                octocode_github::ProviderErrorKind::NotFound,
                "Not Found",
            )
            .with_reason(octocode_github::ProviderErrorReason::RepositoryNotFound),
            "Not Found".to_owned(),
        )
        .hint("replaced")
    };
    let query = json_fixture(r#"{"owner": "o", "repo": "gone"}"#);
    let owned = with_search_repair(
        missing(),
        ToolId::GhStructure,
        &query,
        1,
        Some("o"),
        Some("gone"),
    );
    let calls = owned.calls.as_deref().expect("leads");
    assert_eq!(calls, &repository_recovery(Some("o"), "gone"));
    assert_eq!(
        calls["findRepository2"]["input"]["queries"][0],
        json!({"operation":"list","owner":"o","limit":crate::gh_shared::RECOVERY_LIMIT}),
        "{calls}"
    );
    assert_eq!(owned.hints, [REPOSITORY_SEARCH_HINT.to_owned()]);
    assert_eq!(
        owned.hints[0],
        "Confirm the owner before using a related[] repository."
    );
    assert_eq!(
        owned.message,
        crate::gh_shared::repository_not_found_message("o", "gone")
    );
    // Without an owner there is no listing to offer, and the hint does not
    // promise one.
    let ownerless = with_search_repair(
        missing(),
        ToolId::GhSearchRepo,
        &query,
        1,
        None,
        Some("gone"),
    );
    let calls = ownerless.calls.as_deref().expect("leads");
    assert!(calls.get("findRepository2").is_none(), "{calls}");
    assert_eq!(ownerless.hints, [REPOSITORY_SEARCH_HINT.to_owned()]);
    assert!(
        !ownerless.hints[0].contains("holds"),
        "{:?}",
        ownerless.hints
    );
}

/// Recovery leads never repeat a traversal the caller sent: `.` and `..`
/// resolve lexically and clamp at the repository root.
#[test]
fn recovery_paths_resolve_traversal_inside_the_repository() {
    assert_eq!(super::repo_path("../../../../user"), "user");
    assert_eq!(super::repo_path("src/./a/../b.rs"), "src/b.rs");
    assert_eq!(super::repo_path("../.."), ".");
    assert_eq!(super::repo_path("/docs/"), "docs");
    assert_eq!(super::parent_dir("../../../../user"), ".");
    assert_eq!(super::parent_dir("a/../b/c.md"), "b");
}

/// A listing path resolves `.`, `..` and stray slashes the way the
/// repository names it; one climbing above the root is invalid input.
#[test]
fn listing_paths_resolve_inside_the_repository_or_are_rejected() {
    for (path, listed) in [
        ("./packages/react-dom/npm", "packages/react-dom/npm"),
        ("packages//react-dom/", "packages/react-dom"),
        (
            "packages/react-dom/../react-dom/npm",
            "packages/react-dom/npm",
        ),
        ("a/../b/c", "b/c"),
        (".", ""),
        ("/", ""),
        ("a/..", ""),
    ] {
        assert_eq!(super::listing_path(path).expect(path), listed, "{path}");
    }
    for path in ["..", "../..", "../../etc", "a/../../b", "./.."] {
        let error = super::listing_path(path).expect_err(path);
        assert_eq!(
            error.kind,
            octocode_github::ProviderErrorKind::Validation,
            "{path}"
        );
    }
}

/// A provider tree path is written below the materialize root only when
/// git itself would check it out: no traversal, no segment a filesystem
/// normalizes away, and no git directory under any name a case-folding
/// (HFS, APFS) or NTFS filesystem resolves to `.git` (git's `verify_path`).
#[test]
fn materialize_paths_refuse_git_directories_and_normalized_segments() {
    for path in [
        "README.md",
        "src/lib.rs",
        ".github/workflows/ci.yml",
        ".gitignore",
        "sub/.gitmodules",
        "vendor/foo.git/HEAD",
        "git~2/x",
        ".gitx/config",
    ] {
        assert!(is_repo_relative(path), "{path} is an ordinary file path");
    }
    for path in [
        "",
        " ",
        "/etc/passwd",
        "../x",
        "a/../../x",
        "a\\b",
        "a/./b",
        "./a",
        "a//b",
        "a/",
        ".git",
        ".git/hooks/post-checkout",
        "sub/.git/config",
        ".GIT/config",
        ".Git/HEAD",
        ".git./config",
        ".git /config",
        ".git. . /config",
        ".git::$INDEX_ALLOCATION/config",
        "git~1/config",
        "GIT~1/hooks/x",
        "sub/git~1./config",
        ".g\u{200c}it/config",
        "\u{feff}.git/config",
        ".gi\u{206a}T/config",
    ] {
        assert!(!is_repo_relative(path), "{path:?} must be refused");
    }
}

/// A `fields` pick of keys no row carries names what the rows do carry;
/// with nothing left beside the identifier it names no empty list.
#[test]
fn a_pick_of_absent_fields_never_names_an_empty_list() {
    let mut value = json_fixture(r#"{"files": [{"path": "a"}]}"#);
    pick_rows(&mut value, "files", &["path"], &["bogus".to_owned()]);
    let warning = value["warnings"][0].as_str().expect("warning");
    assert!(warning.contains("bogus"), "{warning}");
    assert!(!warning.contains(": ."), "{warning}");
}

/// A picked identity key is kept whenever a row carries it, and one no row
/// carries is a flag at its default (`lineResolved`, `alsoAt`): no warning
/// names it. A picked non-identity key no row carries is still named.
#[test]
fn a_pick_of_an_identity_key_no_row_carries_warns_nothing() {
    let id = ["path", "lineResolved", "alsoAt"];
    let mut value = json_fixture(r#"{"files": [{"path": "a", "matches": []}]}"#);
    let fields = ["lineResolved".to_owned(), "alsoAt".to_owned()];
    pick_rows(&mut value, "files", &id, &fields);
    assert!(value.get("warnings").is_none(), "{value}");
    let mut value = json_fixture(r#"{"files": [{"path": "a"}]}"#);
    let fields = ["lineResolved".to_owned(), "matchedLines".to_owned()];
    pick_rows(&mut value, "files", &id, &fields);
    let warnings = value["warnings"].to_string();
    assert!(warnings.contains("matchedLines"), "{warnings}");
    assert!(!warnings.contains("lineResolved"), "{warnings}");
}

/// An unread whole comment count is one short coverage sentence: which
/// count is missing, and what `commentsCount` still counts; the output
/// reference defines the whole count, so the note does not.
#[test]
fn the_unread_whole_count_note_is_one_short_sentence() {
    use crate::gh_shared::test_support::default_context;
    let anonymous = octocode_github::RequestContext::new(default_context().budget, None);
    for (context, why) in [
        (default_context(), "GraphQL failed"),
        (anonymous, "needs a token"),
    ] {
        let note = history::whole_count_unread(&context);
        assert!(note.chars().count() <= 150, "{note}");
        assert!(note.starts_with("totalCommentsCount"), "{note}");
        assert!(note.contains(why), "{note}");
        assert!(
            note.contains("commentsCount counts the conversation"),
            "{note}"
        );
    }
}

/// The fit lists the most rows whose page fits: a page that holds every
/// row left is one page, else the largest that fits beside its next
/// call, at least one.
#[test]
fn a_fit_lists_the_most_rows_that_fit() {
    // Each row costs 10 chars, the page 100 more, the next call 50 more.
    let fit = |candidates, rest, window| {
        search::fit_rows(
            candidates,
            window,
            |shown| shown,
            |&shown| 100 + 10 * shown + if shown < rest { 50 } else { 0 },
        )
    };
    assert_eq!(fit(40, 40, 500), 40);
    assert_eq!(fit(40, 40, 499), 34);
    assert_eq!(fit(20, 100, 10_000), 20);
    assert_eq!(fit(5, 5, 10), 1);
    assert_eq!(fit(0, 0, 10), 0);
}

#[test]
fn a_fitting_limit_builds_only_the_requested_page() {
    let mut builds = Vec::new();
    let shown = search::fit_rows(
        20,
        10_000,
        |shown| {
            builds.push(shown);
            shown
        },
        |shown| shown * 10,
    );
    assert_eq!(shown, 20);
    assert_eq!(builds, [20]);
}
