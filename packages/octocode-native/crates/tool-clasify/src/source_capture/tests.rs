use super::*;
use octocode_test_support::json_fixture;

mod glob_resources;
mod key;
mod progress;
mod rows;

/// A selection over one capture's memory says how to judge it in parts.
#[test]
fn a_too_large_selection_says_how_to_judge_it_in_parts() {
    let error = too_large(1_000, "The selected source", IN_PARTS_HINT);
    assert_eq!(error.code, ErrorCode::ClassificationContextTooLarge);
    assert_eq!(error.hints, [IN_PARTS_HINT]);
    assert!(IN_PARTS_HINT.contains("operation:\"sections\""));
    assert!(error.message.starts_with("The selected source exceeds"));
}

fn one_char_pages(count: usize) -> impl FnMut(&Value) -> Result<page::Page, ClassificationError> {
    move |row: &Value| {
        let at = row["at"].as_u64().unwrap_or(0);
        Ok(page::Page {
            content: "x".to_owned(),
            pin: Some("pin".to_owned()),
            next: (at + 1 < count as u64).then(|| json!({ "at": at + 1 })),
        })
    }
}

/// A selection takes as many reader pages as it has: only the state limit
/// ends it, never a page count.
#[test]
fn a_selection_of_many_small_pages_is_captured_whole() {
    let (text, pin) = collect_pages(
        json_fixture(r#"{"at": 0}"#),
        one_char_pages(500),
        1_000,
        false,
    )
    .expect("captured");
    assert_eq!(text.len(), 500);
    assert_eq!(pin.as_deref(), Some("pin"));
    let error = collect_pages(
        json_fixture(r#"{"at": 0}"#),
        one_char_pages(500),
        499,
        false,
    )
    .expect_err("over the state limit");
    assert_eq!(error.code, ErrorCode::ClassificationContextTooLarge);
}

/// A reader that offers a page it already served fails as a defect rather
/// than looping or claiming the selection is too large.
#[test]
fn a_reader_that_repeats_a_page_fails_without_looping() {
    let repeat = |_: &Value| {
        Ok(page::Page {
            content: "x".to_owned(),
            pin: None,
            next: Some(json_fixture(r#"{"at": 0}"#)),
        })
    };
    let error = collect_pages(json_fixture(r#"{"at": 0}"#), repeat, 1_000_000, false)
        .expect_err("repeated page");
    assert_eq!(error.code, ErrorCode::ClassificationContextFailed);
}

#[test]
fn a_withheld_github_source_has_no_bypass_route() {
    let reads = PathPolicy::new(Default::default()).expect("policy");
    for path in [".env", ".env.example", "credentials.json", "a/.ssh/config"] {
        let query = json!({"owner":"o","repo":"r","path":path});
        let error = withheld_github_source(&query, &reads).expect("withheld");
        assert_eq!(error.code, ErrorCode::PathPolicyDenied);
        assert!(error.leads.is_empty());
        assert!(error.hints.join(" ").contains("No read returns it"));
    }
    assert!(withheld_github_source(&json!({"path":"src/a.rs"}), &reads).is_none());
}

/// A fresh read reruns the capture in any later runtime: a GitHub read at the
/// commit the capture resolved, whatever ref was asked, and a local read by
/// path, never with a snapshot this runtime ends with (CLS-C9).
#[test]
fn a_fresh_read_keeps_the_captured_commit_and_no_local_snapshot() {
    const SHA: &str = "0123456789abcdef0123456789abcdef01234567";
    let remote = json_fixture(
        r#"{
            "owner": "octo",
            "repo": "demo",
            "path": "a.rs",
            "ref": "main"
        }"#,
    );
    let read = fresh_read(ToolId::GhGetFileContent, &remote, Some(SHA));
    assert_eq!(read["kind"], "related", "{read:#}");
    assert_eq!(read["input"]["queries"][0]["ref"], SHA, "{read:#}");
    let unpinned = fresh_read(ToolId::GhGetFileContent, &remote, None);
    assert_eq!(
        unpinned["input"]["queries"][0]["ref"], "main",
        "{unpinned:#}"
    );
    let local = fresh_read(
        ToolId::LocalFetch,
        &json_fixture(r#"{"path": "a.rs"}"#),
        Some("digest"),
    );
    let row = &local["input"]["queries"][0];
    assert_eq!(row["path"], "a.rs", "{local:#}");
    assert!(row.get("snapshot").is_none(), "{local:#}");
}
