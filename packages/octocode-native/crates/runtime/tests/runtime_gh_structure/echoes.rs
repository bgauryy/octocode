//! A listing restates no repository its request names: a row's `owner` and
//! `repo` equal to its query's, and the `shared.data` every query of a
//! batch states, are left to the request (the reading rule's last step). A
//! renamed repository's differ and stay (`listing`); the listed `path`
//! stays, since every entry is named from it.
use super::*;

/// Every row and the envelope of a batch over `a/b` state no `owner` or
/// `repo`: each equals its query's.
#[tokio::test]
async fn a_listing_states_no_repository_its_request_names() {
    let server = tree_server(0).await;
    let workspace = Workspace::new();
    let runtime = github(&workspace, &server);
    let outcome = call(
        &runtime,
        "ghStructure",
        json!({"queries": [
            {"operation": "tree", "owner": "a", "repo": "b"},
            {"operation": "tree", "owner": "a", "repo": "b", "ref": SHA}
        ]}),
    )
    .await
    .expect("listing");
    let reply = &outcome.structured_content;
    let rows = reply["results"].as_array().expect("rows");
    assert_eq!(rows.len(), 2, "{reply}");
    for row in rows {
        for echo in ["owner", "repo"] {
            assert!(row["data"].get(echo).is_none(), "{echo}: {reply}");
        }
    }
    for echo in ["owner", "repo", "ref"] {
        assert!(
            reply.pointer(&format!("/shared/data/{echo}")).is_none(),
            "{echo}: {reply}"
        );
    }
    runtime.close().await;
}
