//! The `responsePagination` block states more by `next` alone and the replay
//! fact only when it is true: a localSearch walk reads each page live (no
//! page says `replayed`), an astSearch result cut into display pages replays
//! its saved later pages.

use crate::support::{Run as _, Workspace};
use serde_json::{Value, json};

/// Every page of the walk from `input` to `tool`, each checked against the
/// tool's output contract.
async fn pages(workspace: &Workspace, tool: &str, mut input: Value) -> Vec<Value> {
    let runtime = workspace.runtime(&[("OCTOCODE_STORAGE_MODE", "persistent".to_owned())]);
    let mut pages: Vec<Value> = Vec::new();
    loop {
        let output = runtime
            .run(format!("page-{}", pages.len()), tool.into(), input)
            .await
            .expect("page")
            .structured_content
            .into_value();
        octocode_runtime_base::contracts::validate_output(tool, &output).expect("contract");
        let next = output.pointer("/next/input").cloned();
        pages.push(output);
        match next {
            Some(call) => input = call,
            None => break,
        }
    }
    runtime.close().await;
    assert!(pages.len() > 2, "{tool}: several pages");
    for page in &pages {
        assert!(
            page["responsePagination"].get("hasMore").is_none(),
            "{page}"
        );
        let replayed = page["responsePagination"].get("replayed");
        assert!(
            replayed.is_none() || replayed == Some(&json!(true)),
            "{page}"
        );
    }
    assert!(
        pages[0]["responsePagination"].get("replayed").is_none()
            && pages[0].get("replayed").is_none(),
        "{}",
        pages[0]
    );
    let last = pages.last().expect("last");
    assert!(last["responsePagination"].get("next").is_none(), "{last}");
    pages
}

#[tokio::test]
async fn a_walk_states_no_hasmore_and_replayed_only_when_true() {
    let workspace = Workspace::new();
    let text = (1..=60)
        .map(|line| format!("needle line {line} {}\n", "padding ".repeat(6)))
        .collect::<String>();
    let text = workspace.write("long.txt", text);
    // As many calls as one astSearch result holds whole (a match renders
    // in under 128 chars), so its later pages are display pages of it.
    let code = (1..=crate::support::hits_in_one_window(128))
        .map(|line| format!("needle(\"line {line} {}\");\n", "padding ".repeat(6)))
        .collect::<String>();
    let code = workspace.write("long.ts", code);
    // A live walk: no page replays a saved one.
    let live = pages(
        &workspace,
        "localSearch",
        json!({"queries":[{"path":text,"matchString":["needle"]}],"responseChars":1500}),
    )
    .await;
    for page in &live {
        assert!(page.get("replayed").is_none(), "{page}");
    }
    // One result cut into display pages: every later page replays it.
    let display = pages(
        &workspace,
        "astSearch",
        json!({"queries":[{"operation":"match","path":code,"rule":{"pattern":"needle($A)"}}],"responseChars":1500}),
    )
    .await;
    for page in &display[1..] {
        assert_eq!(page["replayed"], true, "{page}");
    }
}
