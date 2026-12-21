//! An app account is named the same whichever sections a read names: REST
//! writes `renovate[bot]`, GraphQL `renovate` of type `Bot`, and a search by
//! the bare name finds nothing (2026-12-17, vitejs/vite#24490).
use super::*;

/// GitHub's GraphQL answer to whatever the read selects of a pull request a
/// bot opened and a bot merged: an actor's `__typename` only where the
/// document asks for it.
struct AsSelected;

impl wiremock::Respond for AsSelected {
    fn respond(&self, request: &wiremock::Request) -> ResponseTemplate {
        let sent: Value = serde_json::from_slice(&request.body).expect("GraphQL request");
        let document = sent["query"].as_str().expect("document");
        let actor = |field: &str| {
            let typed = document
                .split_once(field)
                .and_then(|(_, rest)| rest.trim_start().strip_prefix('{')?.split_once('}'))
                .is_some_and(|(selection, _)| selection.contains("__typename"));
            if typed {
                json!({"login": "renovate", "__typename": "Bot"})
            } else {
                json!({"login": "renovate"})
            }
        };
        // The header's author comes before any connection's.
        let empty = json!({"totalCount": 0, "pageInfo": {"hasNextPage": false}, "nodes": []});
        ResponseTemplate::new(200).set_body_json(graphql_pr(json!({
            "state": "MERGED", "mergedAt": "2026-01-03T00:00:00Z",
            "author": actor(" author"), "mergedBy": actor("mergedBy"),
            "commentsConn": empty, "reviews": empty, "commits": empty, "files": empty,
            "totalCommentsCount": 0
        })))
    }
}

#[tokio::test]
async fn a_bot_keeps_its_suffix_in_every_combination_of_sections() {
    const SECTIONS: [&str; 7] = [
        "body",
        "files",
        "comments",
        "reviewComments",
        "reviews",
        "commits",
        "stats",
    ];
    const BOT: &str = "renovate[bot]";
    let server = MockServer::builder().start().await;
    Mock::given(method("POST"))
        .and(path("/api/graphql"))
        .respond_with(AsSelected)
        .mount(&server)
        .await;
    for list in [
        "pulls/7/files",
        "pulls/7/reviews",
        "pulls/7/commits",
        "pulls/7/comments",
        "issues/7/comments",
    ] {
        mount_json(
            &server,
            &format!("/api/v3/repos/a/b/{list}"),
            200,
            json!([]),
        )
        .await;
    }
    mount_json(
        &server,
        "/api/v3/repos/a/b/pulls/7",
        200,
        json!({"number": 7, "title": "Bump", "state": "closed", "body": "b",
            "user": {"login": BOT, "type": "Bot"}, "labels": [], "draft": false,
            "merged_by": {"login": BOT, "type": "Bot"}, "merged_at": "2026-01-03T00:00:00Z",
            "base": {"ref": "main", "sha": BASE}, "head": {"ref": "feat", "sha": HEAD},
            "created_at": "2026-01-01T00:00:00Z", "comments": 0, "review_comments": 0,
            "commits": 0, "changed_files": 0, "additions": 0, "deletions": 0}),
    )
    .await;
    let mut merged_by = 0;
    for picked in 0..1_usize << SECTIONS.len() {
        let sections = SECTIONS
            .iter()
            .enumerate()
            .filter(|(at, _)| picked >> at & 1 == 1)
            .map(|(_, section)| *section)
            .collect::<Vec<_>>();
        let mut row = json!({"operation": "pullRequest", "owner": "a", "repo": "b", "number": 7});
        if !sections.is_empty() {
            row["sections"] = json!(sections);
        }
        let out = read(&server, row).await;
        let pr = &out.data["pullRequests"][0];
        assert_eq!(pr["author"], BOT, "{sections:?}: {pr}");
        if let Some(merger) = pr.get("mergedBy") {
            assert_eq!(merger, BOT, "{sections:?}: {pr}");
            merged_by += 1;
        }
    }
    assert!(merged_by > 0, "some combination names who merged it");
}

#[tokio::test]
async fn null_graphql_authors_read_as_ghost_across_header_comments_and_reviews() {
    let server = MockServer::builder().start().await;
    mount_graphql(
        &server,
        graphql_pr(json!({
            "author": null,
            "comments": {"totalCount": 1},
            "commentsConn": {
                "pageInfo": {"hasNextPage": false},
                "nodes": [{
                    "databaseId": 10,
                    "author": null,
                    "body": "comment from deleted actor",
                    "createdAt": "2026-01-01T00:00:00Z",
                    "updatedAt": "2026-01-01T00:00:00Z",
                    "url": "https://x"
                }]
            },
            "reviews": {
                "pageInfo": {"hasNextPage": false},
                "nodes": [{
                    "databaseId": 20,
                    "author": null,
                    "state": "APPROVED",
                    "body": "approved before account deletion",
                    "submittedAt": "2026-01-02T00:00:00Z",
                    "commit": {"oid": HEAD}
                }]
            }
        })),
    )
    .await;
    let out = read(
        &server,
        json!({
            "operation": "pullRequest",
            "owner": "a",
            "repo": "b",
            "number": 7,
            "sections": ["comments", "reviews"]
        }),
    )
    .await;
    let pr = &out.data["pullRequests"][0];
    assert_eq!(pr["author"], "ghost", "{pr}");
    assert_eq!(pr["comments"][0]["author"], "ghost", "{pr}");
    assert_eq!(pr["reviews"][0]["author"], "ghost", "{pr}");
}
