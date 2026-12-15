use super::projection;
use octocode_contract_types::GhSearchHistoryQueryPullRequestFieldsItem::*;
use octocode_github::PullProjection;

#[test]
fn use_evidence_already_fetched_for_body_picks() {
    assert!(projection(&[Body, Title]) == Some(PullProjection::default()));
    assert!(projection(&[]) == Some(PullProjection::SUMMARY));
    assert!(projection(&[Body, Labels]).is_none());
    assert!(projection(&[ReactionCount]).is_none());
}

#[tokio::test]
async fn a_cursor_never_becomes_a_rest_page_when_fields_or_route_change() {
    use crate::gh_shared::test_support::{default_context, one_shot_provider};
    let server = wiremock::MockServer::start().await;
    let provider = one_shot_provider(&server);
    for (field, searching) in [("labels", false), ("title", true)] {
        let query = super::HistorySearch::new(
            serde_json::from_value(serde_json::json!({
                "operation":"pullRequest", "owner":"o", "repo":"r", "fields":[field],
                "page":2, "after":"position"
            }))
            .unwrap(),
        )
        .unwrap();
        let error = super::fetch(
            &provider.transport,
            &query,
            2,
            10,
            searching,
            &default_context(),
        )
        .await
        .err()
        .unwrap();
        assert_eq!(error.kind, octocode_github::ProviderErrorKind::Validation);
    }
    assert!(server.received_requests().await.unwrap().is_empty());
}

#[test]
fn an_author_pick_does_not_need_the_base_branch_or_dates() {
    let selected = projection(&[Title, Author]).unwrap();
    assert!(
        selected
            == PullProjection {
                author: true,
                ..Default::default()
            }
    );
}

#[test]
fn rename_metadata_skips_unrelated_patch_content_and_preserves_path_escapes() {
    let raw = br#"{"parents":[{"sha":"first"},{"sha":"other"}],"files":[
        {"filename":"a","status":"modified","previous_filename":"irrelevant"},
        {"filename":"b","status":"added","previous_filename":null},
        {"filename":"a","status":"renamed","previous_filename":"old\nname","patch":"@@ discarded @@","metadata":{"nested":[1,2]}}
    ]}"#;
    let rename = super::decode_rename(raw, "pin", "a").expect("rename");
    assert_eq!(rename.previous_path, "old\nname");
    assert_eq!(rename.parent.as_deref(), Some("first"));
    assert!(super::decode_rename(raw, "pin", "b").is_none());
    assert!(super::decode_rename(&raw[..raw.len() - 1], "pin", "a").is_none());
    assert!(super::decode_rename(br#"{"files":[["a","renamed","fake"]]}"#, "pin", "a").is_none());
    let malformed =
        br#"{"files":[42,{"filename":"a","status":"added","previous_filename":"old"}]}"#;
    let rename = super::decode_rename(malformed, "pin", "a").expect("mixed files");
    assert!(rename.parent.is_none());
    assert_eq!(rename.previous_path, "old");
}
