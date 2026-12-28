//! The call's brief (`mainGoal`, `reasoning`) is the caller's prose beside
//! `queries` or a cursor: it passes the gate as a row's prose does, so a
//! credential in it is refused with the prose repair, wherever it would go.
use super::*;
use serde_json::json;

/// A fake GitHub token: `ghp_` and 36 alphanumerics.
const TOKEN: &str = "ghp_a1B2c3D4e5F6g7H8i9J0k1L2m3N4o5P6q7R8";

#[test]
fn a_clean_brief_passes_as_sent() {
    let security = ContentSecurity::new();
    for sent in [
        json!({"mainGoal": "Why retries stop", "reasoning": "Find the cap", "queries": [{"path": "."}]}),
        json!({"mainGoal": "Why retries stop", "cursor": "issued"}),
        json!({"queries": [{"path": "."}]}),
    ] {
        let mut input = sent.clone();
        security
            .check_call_brief(&mut input)
            .expect("a clean brief passes");
        assert_eq!(input, sent);
    }
}

#[test]
fn a_credential_in_the_brief_is_refused_with_the_prose_repair() {
    let security = ContentSecurity::new();
    for field in ["mainGoal", "reasoning"] {
        let mut input = json!({"queries": [{"path": "."}]});
        input[field] = json!(format!("use {TOKEN} to read it"));
        let issues = security.check_call_brief(&mut input).expect_err(field);
        let [issue] = issues.as_slice() else {
            panic!("one issue: {issues:?}");
        };
        assert_eq!(issue.path, vec![field.to_owned()], "{issue:?}");
        assert!(
            issue
                .message
                .contains("remove the credential from the text"),
            "{issue:?}"
        );
        assert!(!issue.message.contains(TOKEN), "{issue:?}");
    }
}

#[test]
fn a_brief_longer_than_a_query_string_is_refused() {
    let security = ContentSecurity::new();
    let brief = |length: usize| json!({"queries": [{"path": "."}], "mainGoal": "a".repeat(length)});
    security
        .check_call_brief(&mut brief(MAX_STRING_LENGTH))
        .expect("the longest brief passes");
    let issues = security
        .check_call_brief(&mut brief(MAX_STRING_LENGTH + 1))
        .expect_err("one character over");
    assert!(issues[0].message.contains("mainGoal"), "{issues:?}");
}
