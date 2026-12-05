//! A saved page whose response is gone and cannot be retained again serves
//! the rest of the response from that page on: the pages before it are not
//! sent twice. The response is one read cut into display pages
//! ([`crate::support::display`]).

use crate::support::{Run as _, Workspace, display};
use serde_json::json;
use std::path::Path;

fn evict(dir: &Path) {
    for entry in std::fs::read_dir(dir).expect("store").flatten() {
        std::fs::remove_file(entry.path()).expect("evict entry");
    }
}

#[cfg(unix)]
#[tokio::test]
async fn a_page_that_cannot_be_retained_again_serves_from_its_own_page_to_the_end() {
    use std::os::unix::fs::PermissionsExt;
    let workspace = Workspace::new();
    // One read, so the tail is the rest of that one response.
    let file = workspace.write("saved.txt", display::line());
    let store = workspace.home.join("tmp/response-pages");
    let env = [("OCTOCODE_STORAGE_MODE", "persistent".to_owned())];
    let runtime = workspace.runtime(&env);
    let first = runtime
        .run(
            "first".into(),
            display::TOOL.into(),
            json!({"queries":[display::query(&file)],"responseChars":600}),
        )
        .await
        .expect("first page")
        .structured_content
        .into_value();
    let seen = display::joined_content(std::slice::from_ref(&first), 0);
    let next = first
        .pointer("/next/input")
        .cloned()
        .expect("a second page");
    runtime.close().await;
    evict(&store);
    std::fs::set_permissions(&store, std::fs::Permissions::from_mode(0o500)).expect("read-only");
    let runtime = workspace.runtime(&env);
    let tail = runtime
        .run("later".into(), display::TOOL.into(), next)
        .await
        .expect("the page is served")
        .structured_content
        .into_value();
    runtime.close().await;
    std::fs::set_permissions(&store, std::fs::Permissions::from_mode(0o700)).expect("restore");
    let tail_text = display::joined_content(std::slice::from_ref(&tail), 0);
    assert!(!seen.is_empty() && !tail_text.is_empty(), "{first}");
    // The first page and the tail join to the whole read: nothing again,
    // nothing lost.
    assert_eq!(
        display::tokens_in(&format!("{seen}{tail_text}")),
        display::every_token(),
        "no earlier text again, none lost: {tail}"
    );
    assert!(tail.pointer("/next").is_none(), "{tail}");
    assert!(
        tail["warnings"].as_array().is_some_and(|w| !w.is_empty()),
        "{tail}"
    );
    let tail_rows = tail["results"].as_array().expect("results array");
    assert_eq!(
        tail_rows.len(),
        1,
        "split rowParts must rejoin into a single row without duplicate index: {tail}"
    );
    assert!(
        tail_rows.iter().all(|row| row.get("rowPart").is_none()),
        "unpaged tail must never emit rowPart fragments: {tail}"
    );
}
