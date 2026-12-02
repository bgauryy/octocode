use super::*;
use octocode_test_support::json_fixture;

#[test]
fn credential_keys_are_rejected_without_echoing_or_renaming_them() {
    let token = format!("ghp_{}", "a".repeat(36));
    let params = serde_json::json!({"content":[{"nested":{token.clone():"ordinary value"}}]});
    let checked = ContentSecurity::new().validate_content_parameters(&params, 32_000);
    assert!(!checked.is_valid);
    assert!(checked.has_secrets);
    assert!(!format!("{checked:?}").contains(&token));
}

#[test]
fn only_declared_content_inherits_the_current_evidence_limit() {
    let policy = ContentSecurity::new();
    let evidence = serde_json::json!({"content":{"draft":"x".repeat(20_000)}});
    assert!(
        policy
            .validate_content_parameters(&evidence, 32_000)
            .is_valid
    );
    assert!(!policy.validate_input_parameters(&evidence).is_valid);
    for other in [
        serde_json::json!({"matchString":"x".repeat(20_000)}),
        serde_json::json!({"resources":[{"value":"x".repeat(20_000)}]}),
        serde_json::json!({"filter":{"content":"x".repeat(20_000)}}),
    ] {
        assert!(!policy.validate_content_parameters(&other, 32_000).is_valid);
    }
}

#[test]
fn content_limit_counts_complete_unicode_evidence_and_nested_arrays() {
    let policy = ContentSecurity::new();
    let unicode = serde_json::json!({"content":[[{"text":"😀".repeat(20_000)}]]});
    assert!(
        policy
            .validate_content_parameters(&unicode, 32_000)
            .is_valid
    );
    let over = serde_json::json!({"content":["a".repeat(17_000),"b".repeat(17_000)]});
    assert!(!policy.validate_content_parameters(&over, 32_000).is_valid);
    let long = serde_json::json!({"content":"x".repeat(40_000)});
    assert!(!policy.validate_content_parameters(&long, 32_000).is_valid);
    assert!(policy.validate_content_parameters(&long, 256_000).is_valid);
    let token = format!("ghp_{}", "a".repeat(37));
    let value =
        serde_json::json!({"content":[[{"text":format!("{} {token}","a".repeat(20_000))}]]});
    let checked = policy.validate_content_parameters(&value, 32_000);
    assert!(checked.is_valid && checked.has_secrets);
    assert!(
        !serde_json::to_string(&checked.sanitized_params)
            .unwrap()
            .contains(&token)
    );
}

#[test]
fn nested_arrays_cannot_bypass_parameter_bounds() {
    let policy = ContentSecurity::new();
    assert!(
        !policy
            .validate_input_parameters(&serde_json::json!({"x":[["x".repeat(10_001)]]}))
            .is_valid
    );
    assert!(
        !policy
            .validate_input_parameters(&serde_json::json!({"x":[[(0..101).collect::<Vec<_>>()]]}))
            .is_valid
    );
    let mut deep = serde_json::json!("safe");
    for _ in 0..25 {
        deep = serde_json::json!([deep]);
    }
    assert!(
        !policy
            .validate_input_parameters(&serde_json::json!({"x":deep}))
            .is_valid
    );
}

#[test]
fn split_key_window_does_not_leak_through_sanitize_text() {
    let policy = ContentSecurity::new();
    let window = "config header line\n-----BEGIN RSA PRIVATE KEY-----\nMIIEpQIBAAKCAQEA7Yn8xK2vJ9qLmN3pQrStUvWxYz0123456789AbCdEfGhIjKlMn";
    let result = policy.sanitize_text(window, Some(Path::new("secrets/key.pem")));
    assert!(result.has_secrets, "split key window must be flagged");
    assert!(
        !result.content.contains("MIIEpQIB"),
        "key body leaked from a split search/read window: {}",
        result.content
    );
}

#[test]
fn body_only_pem_window_does_not_leak_through_sanitize_text() {
    let policy = ContentSecurity::new();
    let key_body = "MIIEpQIBAAKCAQEA7Yn8xK2vJ9qLmN3pQrStUvWxYz0123456789AbCdEfGhIjKlMn";
    let result = policy.sanitize_text(key_body, Some(Path::new("secrets/deploy-key.pem")));
    assert!(result.has_secrets, "body-only PEM window must be flagged");
    assert!(
        !result.content.contains(key_body),
        "key body leaked from a body-only search/read window: {}",
        result.content
    );
    assert_eq!(
        result.content.lines().count(),
        key_body.lines().count(),
        "redaction must preserve source-line mapping"
    );
}

#[test]
/// Non-UTF-8 text decodes by the engine's one source rule, as localFetch
/// shows the same bytes: no valid UTF-8 sequence reads as Latin-1, and
/// mostly-UTF-8 text keeps UTF-8 with stray bytes replaced.
fn non_utf8_text_decodes_like_local_fetch_reads() {
    let policy = ContentSecurity::new();
    for (bytes, expected) in [
        (&[b'a', 0xff, b'b'][..], "a\u{ff}b"),
        (
            "é".as_bytes()
                .iter()
                .chain(&[0xff])
                .copied()
                .collect::<Vec<_>>()
                .leak(),
            "é\u{fffd}",
        ),
    ] {
        let result = policy
            .validate_text_bytes(bytes, None, 8)
            .expect("security test setup should succeed");
        assert_eq!(result.content, expected);
        assert_eq!(result.content, octocode_engine::text::decode(bytes).text);
    }
}

#[test]
fn builtin_sanitization_result_is_lossless_through_policy_wrapper() {
    let policy = ContentSecurity::new();
    let corpus = [
        (format!("const token = \"ghp_{}\";", "a".repeat(37)), None),
        (
            "requestId = 550e8400-e29b-41d4-a716-446655440000".to_owned(),
            None,
        ),
        (
            "apiVersion: v1\nkind: Secret\ndata:\n  password: c3VwZXJzZWNyZXQ=".to_owned(),
            Some(Path::new("k8s/secret.yaml")),
        ),
    ];
    for (content, path) in corpus {
        let expected = octocode_security::sanitizer::sanitize_content_in(
            &content,
            crate::security::content::value_form(path),
        )
        .expect("portable sanitizer");
        let actual = policy.sanitize_text(&content, path);
        assert_eq!(actual.content, expected.content);
        assert_eq!(actual.has_secrets, expected.has_secrets);
        assert_eq!(actual.secrets_detected, expected.secrets_detected);
        assert_eq!(actual.warnings, expected.warnings);
    }
}
#[test]
fn nested_array_string_leaves_are_sanitized() {
    let policy = ContentSecurity::new();
    let token = format!("ghp_{}", "a".repeat(37));
    let result = policy.validate_input_parameters(&serde_json::json!({
        "x": [[token]]
    }));
    assert!(result.has_secrets, "nested-array secret must be detected");
    assert!(
        !serde_json::to_string(&result.sanitized_params)
            .expect("serializable sanitized map")
            .contains("ghp_"),
        "token leaked from a nested array"
    );
}

#[test]
fn parameters_reject_dangerous_keys_and_keep_safe_partial_data() {
    let policy = ContentSecurity::new();
    let result = policy.validate_input_parameters(&json_fixture(r#"{"ok": "x", "prototype": {}}"#));
    assert!(!result.is_valid);
    assert_eq!(result.sanitized_params["ok"], "x");
    assert!(!result.sanitized_params.contains_key("prototype"));
}

#[test]
fn secret_fields_name_every_rewritten_leaf() {
    let policy = ContentSecurity::new();
    let token = format!("ghp_{}", "a".repeat(36));
    let result = policy.validate_input_parameters(&serde_json::json!({
        "matchString": token,
        "keywords": ["safe", token],
        "outer": {"key": token},
        "grid": [[token]],
        "rows": [{"inner": token}],
        "clean": "needle",
    }));
    assert!(result.has_secrets);
    assert_eq!(
        result.secret_fields,
        [
            "grid[]",
            "keywords[]",
            "matchString",
            "outer.key",
            "rows[].inner"
        ]
    );
    let clean = policy.validate_input_parameters(&json_fixture(r#"{"matchString": "needle"}"#));
    assert!(clean.secret_fields.is_empty());
}

#[test]
fn continuation_shaped_values_are_not_credentials() {
    let policy = ContentSecurity::new();
    for value in [
        "lexical-live-0123456789abcdef:845e0d1f0b51e9d91d398dac8fdc9d3a0b88cb954e6434e78a56ff2b753a9a16",
        "824df86de3bc3a3ff0c6201874d42955e8b5b12a0",
        "3bc3a3ff0",
        "MAX_STRING_LENGTH",
        "fn validate_input_parameters",
    ] {
        let result = policy.validate_input_parameters(&serde_json::json!({"field": value}));
        assert!(
            result.secret_fields.is_empty(),
            "{value} flagged as a secret"
        );
    }
}

#[test]
fn frozen_input_bounds_and_nested_secret_projection_match_reference() {
    let policy = ContentSecurity::new();
    let oversized = serde_json::json!({"text": "x".repeat(10_001)});
    let result = policy.validate_input_parameters(&oversized);
    assert!(!result.is_valid);
    assert!(!result.sanitized_params.contains_key("text"));

    let oversized_array = serde_json::json!({"items": (0..101).collect::<Vec<_>>()});
    let result = policy.validate_input_parameters(&oversized_array);
    assert!(!result.is_valid);
    assert!(!result.sanitized_params.contains_key("items"));

    let token = format!("ghp_{}", "a".repeat(37));
    let nested = serde_json::json!({"outer": {"key": token}});
    let result = policy.validate_input_parameters(&nested);
    assert!(result.has_secrets);
    assert!(result.is_valid);
    assert!(
        !serde_json::to_string(&result.sanitized_params)
            .expect("serializable sanitized map")
            .contains("ghp_")
    );
}

/// The text a provider reads of a source a reader showed is the text the
/// reader showed: the provider's pass over it hides nothing further, so each
/// value keeps the one placeholder it has in every view, and what follows a
/// value (a literal's escape, the next header) stays in both.
#[test]
fn the_provider_reads_a_shown_source_as_it_was_shown() {
    let value = "ghp_Zq8Wv3Xr7Tn2Lp5Ab1Cd9Ef4Gh6Jk8Lm0Np2Q";
    let source = format!(
        "const apiKey = \"{value}\\r\\n\";\napiKey = \"{value}\\r\\nHost: example.com\";\nconst h = \"Authorization: Bearer {value}\";\n"
    );
    let policy = ContentSecurity::new();
    // Every file's view hides the token alone, and the provider's view is
    // that view all the same.
    for path in ["src/req.js", "docs/req.md", "conf/app.properties"] {
        let shown = policy
            .sanitize_text(&source, Some(Path::new(path)))
            .content
            .into_owned();
        assert!(!shown.contains(value), "{path}: {shown}");
        assert!(
            shown.contains("Authorization: Bearer [REDACTED-"),
            "{path}: {shown}"
        );
        assert!(shown.contains("\\r\\n\";"), "{path}: {shown}");
        assert!(shown.contains("Host: example.com"), "{path}: {shown}");
        let mut state = serde_json::json!({"content": shown.clone()});
        policy.sanitize_data(&mut state);
        assert_eq!(
            state["content"],
            shown.as_str(),
            "{path}: the provider's view"
        );
        let row = serde_json::json!({"content": shown.clone(), "questions": {"q": {"type": "bool", "instructions": "is it set"}}});
        let checked = policy
            .check_input(
                row,
                crate::security::InputPolicy::ClasifyEvidence {
                    content_limit: crate::id::clasify_policy::REQUEST_BYTES,
                },
            )
            .expect("admitted");
        assert_eq!(
            checked["content"],
            shown.as_str(),
            "{path}: the gate's view"
        );
    }
}

/// D6 (round 13): clasify's inline content reaches the provider judged as a
/// read of text of no known file judges it: the provider's pass over the
/// admitted evidence hides nothing a pathless read shows (`apiKey: null,`,
/// `token: this.token,`, `DB_PASS=Fake0Moo`, a block scalar), and each known
/// secret it hides keeps the read's one placeholder.
#[test]
fn the_provider_reads_inline_content_as_a_pathless_read_shows_it() {
    let policy = ContentSecurity::new();
    let content = "const config = {\n  apiKey: null,\n  token: this.token,\n  password: undefined,\n};\nDB_PASS=Fake0Moo\ndb:\n  password: |\n    Fz8kQ2mL9xW4\napi_key = \"ghp_Zq8Wv3Xr7Tn2Lp5Ab1Cd9Ef4Gh6Jk8Lm0Np2Q\"\n";
    let read = policy.sanitize_text(content, None).content.into_owned();
    for shown in [
        "apiKey: null,",
        "token: this.token,",
        "password: undefined,",
        "DB_PASS=Fake0Moo",
        "  password: |\n    Fz8kQ2mL9xW4\n",
    ] {
        assert!(read.contains(shown), "{shown:?}: {read}");
    }
    assert!(!read.contains("Zq8Wv3Xr7"), "{read}");
    for mut state in [
        serde_json::json!({"content": read.clone()}),
        serde_json::json!({"context": "  Research context\n", "content": {"file": {"text": read.clone()}}}),
    ] {
        let before = state.clone();
        policy.sanitize_data(&mut state);
        assert_eq!(state, before, "the provider's view is the read's");
    }
    // The raw text, never admitted, is judged the same way at the boundary.
    let mut raw = serde_json::json!({"content": content});
    policy.sanitize_data(&mut raw);
    assert_eq!(raw["content"], read.as_str());
}

/// A stored leaf is judged by its own source path: a value a read of that
/// file would hide is not kept, one such a read shows stays, and a leaf with
/// no path counts as code.
#[test]
fn a_stored_leaf_is_judged_by_its_own_source_path() {
    let policy = ContentSecurity::new();
    for (leaf, path, secret) in [
        ("password: letmein", Some("conf/app.yaml"), "letmein"),
        ("password: letmein", Some("conf/app.yaml.bak"), "letmein"),
        ("password=letmein1", Some("app.properties"), "letmein1"),
        (
            "https://raw.example/o/r/main/README.md?token=ABTH2BQWERTYUIOP",
            Some("README.md"),
            "ABTH2BQWERTYUIOP",
        ),
        (
            "fetch(\"/x?token=ABTH2BQWERTYUIOP\")",
            None,
            "ABTH2BQWERTYUIOP",
        ),
        ("password = \"hunter2x!\";", Some("src/lib.rs"), "hunter2x!"),
    ] {
        let kept = policy.sanitize_stored_leaf(leaf, path).expect("redacted");
        assert!(!kept.contains(secret), "{leaf} {path:?}: {kept}");
    }
    for (leaf, path) in [
        ("let password = input;", Some("src/lib.rs")),
        ("password: hunter2x", Some("src/lib.rs")),
        ("password: letmein", None),
        ("let id = 5;", None),
    ] {
        assert_eq!(
            policy.sanitize_stored_leaf(leaf, path),
            None,
            "{leaf} {path:?}"
        );
    }
}

/// A row shown with no proof from its source is judged by the file it came
/// from: a config file's bare value after a label is hidden, a code file's
/// identifier after a label stays, and a row of no file counts as code.
#[test]
fn an_unproven_row_is_judged_by_its_source_path() {
    use super::super::{ContentSecurity, row_shown_unchecked};
    use std::path::Path;
    let hidden = row_shown_unchecked(
        &ContentSecurity::new(),
        "password: letmein",
        Some(Path::new("conf/app.yaml.bak")),
    );
    assert!(
        !hidden.contains("letmein") && hidden.contains("[REDACTED-"),
        "{hidden}"
    );
    let env = row_shown_unchecked(
        &ContentSecurity::new(),
        "PASSWORD=letmein1",
        Some(Path::new("service.env")),
    );
    assert!(!env.contains("letmein1"), "{env}");
    for (row, path) in [
        ("let password = input;", Some("src/lib.rs")),
        ("password: letmein", Some("src/lib.rs")),
        ("password: letmein", None),
    ] {
        assert_eq!(
            row_shown_unchecked(&ContentSecurity::new(), row, path.map(Path::new)),
            row,
            "{row} {path:?}"
        );
    }
}

#[test]
fn dotenv_backtick_and_unclosed_multiline_values_redact_fail_closed() {
    use super::super::{ContentSecurity, row_shown_unchecked};
    use std::path::Path;
    let security = ContentSecurity::new();

    let backtick = "CERT=`line-one\nsecret-line-two\nline-three`\nVISIBLE=1\n";
    let hidden = row_shown_unchecked(&security, backtick, Some(Path::new(".env.example")));
    assert!(!hidden.contains("line-one"), "{hidden}");
    assert!(!hidden.contains("secret-line-two"), "{hidden}");
    assert!(!hidden.contains("line-three"), "{hidden}");
    assert_eq!(hidden.lines().count(), backtick.lines().count(), "{hidden}");

    let unclosed = "SECRET=\"first-line\nsecond-line-without-equals\nthird-line-leaked\n";
    let hidden_unclosed = row_shown_unchecked(&security, unclosed, Some(Path::new(".env.example")));
    assert!(!hidden_unclosed.contains("first-line"), "{hidden_unclosed}");
    assert!(
        !hidden_unclosed.contains("second-line-without-equals"),
        "{hidden_unclosed}"
    );
    assert!(
        !hidden_unclosed.contains("third-line-leaked"),
        "{hidden_unclosed}"
    );
    assert_eq!(
        hidden_unclosed.lines().count(),
        unclosed.lines().count(),
        "{hidden_unclosed}"
    );
}
