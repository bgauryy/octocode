use super::*;
use octocode_contract_types::ErrorCode;

/// A scanner refusal reaches the provider error as the scanner's own
/// message (the reason the text was withheld), not its code.
#[test]
fn provider_text_refusals_carry_the_scanner_message() {
    struct Refusing;
    impl ContentScan for Refusing {
        fn sanitize(
            &self,
            _: &str,
            _: &Path,
        ) -> Result<(String, Vec<String>), (ErrorCode, String)> {
            Err((
                ErrorCode::ContentSecurityLimit,
                "The selected content view exceeds the secret scanner size limit.".into(),
            ))
        }
    }
    let error = sanitize_provider_text(&Refusing, "text", Path::new("github-history"))
        .expect_err("refused");
    assert_eq!(error.kind, ProviderErrorKind::Validation);
    assert_eq!(
        &*error.message,
        "The selected content view exceeds the secret scanner size limit."
    );
}

#[test]
fn sanitize_provider_json_redacts_nested_secrets_and_counts_replacements() {
    use octocode_runtime_base::security::ContentSecurity;
    use serde_json::json;

    let security = ContentSecurity::new();
    let bare_secret = format!("ghp_{}", "A1b2C3d4E5f6".repeat(3));
    let mut payload = json!({
        "title": format!("Leak echo: {bare_secret}"),
        "nested": {
            "items": [
                {"body": format!("token = \"{bare_secret}\"")},
                {"safe": "ordinary text"}
            ]
        }
    });
    let replaced =
        sanitize_provider_json(&security, &mut payload, Path::new("issue.md")).expect("sanitized");
    assert_eq!(
        replaced, 2,
        "both contextual and bare copies carry placeholders"
    );
    let dumped = payload.to_string();
    assert!(!dumped.contains(&bare_secret), "secret leaked in {dumped}");
    assert_eq!(payload["nested"]["items"][1]["safe"], "ordinary text");
}
