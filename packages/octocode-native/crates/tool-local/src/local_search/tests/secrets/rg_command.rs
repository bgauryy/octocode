//! A command an agent writes is read by Octocode, never run by a shell or an
//! `rg` binary: the row it reads as is searched as every localSearch row is,
//! so a secret is masked before matching and redacted in what is shown. All
//! key material is fake.
use super::*;
use octocode_runtime_base::id::ToolId;

/// The query `command` is admitted as on the agent's own path, its search
/// run over `root` and its row as an agent receives it.
fn agent_search(root: &std::path::Path, command: &str) -> (LocalSearchResult, serde_json::Value) {
    let rows = octocode_runtime_base::contracts::prepare_rows(
        "localSearch",
        serde_json::json!({"queries": [{"rgCommand": command}]}),
    )
    .unwrap_or_else(|error| panic!("{command}: {error:?}"));
    let [row] = rows.as_slice() else {
        panic!("{command}: one row")
    };
    let row = row
        .clone()
        .unwrap_or_else(|error| panic!("{command}: {error:?}"));
    let query: LocalSearchQuery = serde_json::from_value(row).expect("a localSearch query");
    let (policy, security) = policy_for(root);
    let result = search_in(&query, &policy, &security, None).expect("search");
    let mut row = result.to_row().expect("row");
    if result.status == crate::local_search::SearchStatus::Empty {
        row["status"] = serde_json::json!("empty");
    }
    let published = octocode_runtime_base::test_support::published(ToolId::LocalSearch, &row);
    (result, published)
}

#[test]
fn a_command_searches_masked_text_and_shows_it_redacted() {
    let dir = octocode_runtime_base::test_support::Fixture::new();
    let root = dir.0.as_path().canonicalize().expect("root");
    let token = format!("ghp_{}", "a1B2c3D4".repeat(5));
    fs::write(
        root.join("config.txt"),
        format!("needle = \"{token}\"\nplain needle\n"),
    )
    .expect("fixture");
    let at = root.to_string_lossy().into_owned();
    // The secret's bytes, in any piece a reply could carry.
    let secret = &token["ghp_".len()..];
    let leaks = |out: &serde_json::Value| {
        let text = out.to_string();
        text.contains(secret) || text.contains(&secret[..12])
    };

    // A hit on the secret's line shows the line redacted.
    let (found, shown) = agent_search(&root, &format!("rg needle '{at}'"));
    assert_eq!(found.files.len(), 1, "{shown}");
    assert!(shown.to_string().contains("[REDACTED-"), "{shown}");
    assert!(!leaks(&shown), "{shown}");

    // The masked text matches nothing, in any view or engine: what a read
    // withholds no search can find.
    for command in [
        format!("rg ghp_ '{at}'"),
        format!("rg -o 'ghp_[A-Za-z0-9]+' '{at}'"),
        format!("rg -P 'ghp_\\w{{8}}' '{at}'"),
        format!("rg -c ghp_ '{at}'"),
        format!("rg -l a1B2c3D4 '{at}'"),
    ] {
        let (found, out) = agent_search(&root, &command);
        assert!(found.files.is_empty(), "{command}: {out}");
        assert!(!leaks(&out), "{command}: {out}");
    }
}
