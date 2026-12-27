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
fn a_filename_does_not_identify_a_body_only_key() {
    let policy = ContentSecurity::new();
    let body = "MIIEpQIBAAKCAQEA7Yn8xK2vJ9qLmN3pQrStUvWxYz0123456789AbCdEfGhIjKlMn";
    let result = policy.sanitize_text(body, Some(Path::new("secrets/deploy-key.pem")));
    assert!(!result.has_secrets);
    assert_eq!(result.content, body);
}

#[test]
/// Non-UTF-8 text decodes by the engine's one source rule, as localFetch
/// shows the same bytes: no valid UTF-8 sequence reads as Latin-1, and
/// mostly-UTF-8 text keeps UTF-8 with stray bytes replaced.
fn non_utf8_text_decodes_like_local_fetch_reads() {
    let policy = ContentSecurity::new();
    let mostly_utf8 = ["é".as_bytes(), &[0xff]].concat();
    for (bytes, expected) in [
        (&[b'a', 0xff, b'b'][..], "a\u{ff}b"),
        (&mostly_utf8[..], "é\u{fffd}"),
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
        screen_provider_state(&policy, &mut state);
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

#[test]
fn captured_source_keys_pass_the_same_gate_as_values() {
    let token = format!("ghp_{}", "x".repeat(36));
    let mut state = serde_json::json!({
        "source": {"path": "src/config.rs"},
        "text": "const OPTIONS: &str = \"public\";",
        (token.clone()): {"next": {"tool": token.clone()}},
    });
    screen_provider_state(&ContentSecurity::new(), &mut state);
    assert!(!state.to_string().contains(&token));
    assert_eq!(state["text"], "const OPTIONS: &str = \"public\";");
    assert_eq!(state.as_object().unwrap().len(), 3);
}

#[test]
fn captured_source_redaction_also_protects_repeated_values() {
    let secret = "syntheticPasswordValue83";
    let mut state = serde_json::json!({
        "source": {"path": "config/settings.yaml"},
        "text": format!("password: {secret}\n"),
        "capture": secret,
    });
    screen_provider_state(&ContentSecurity::new(), &mut state);
    assert!(!state.to_string().contains(secret));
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
        screen_provider_state(&policy, &mut state);
        assert_eq!(state, before, "the provider's view is the read's");
    }
    // The raw text, never admitted, is judged the same way at the boundary.
    let mut raw = serde_json::json!({"content": content});
    screen_provider_state(&policy, &mut raw);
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
            "https://raw.example/o/r/main/README.md?access_token=ABTH2BQWERTYUIOP",
            Some("README.md"),
            "ABTH2BQWERTYUIOP",
        ),
        (
            "fetch(\"/x?access_token=ABTH2BQWERTYUIOP\")",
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
fn ordinary_multiline_values_stay_and_known_tokens_are_hidden() {
    let security = ContentSecurity::new();
    let token = format!("ghp_{}", "a".repeat(36));
    for quote in ['"', '\'', '`'] {
        let source = format!("MESSAGE={quote}first line\n{token}\nlast line{quote}\nVISIBLE=1\n");
        let hidden =
            super::super::row_shown_unchecked(&security, &source, Some(Path::new(".env.example")));
        assert!(!hidden.contains(&token));
        for kept in ["first line", "last line", "VISIBLE=1"] {
            assert!(hidden.contains(kept), "{hidden}");
        }
        assert_eq!(hidden.lines().count(), source.lines().count());
    }
}

#[test]
fn known_secret_policy_keeps_ordinary_dotenv_values() {
    let security = ContentSecurity::new();
    let text = "PORT=3000\nNODE_ENV=development\nFEATURE_ENABLED=true\nPUBLIC_ORIGIN=https://example.com\nMESSAGE=\"hello\nworld\"\n";
    for name in [".env", ".env.example", "service.env", ".env.local.bak"] {
        let scanned = security.sanitize_text(text, Some(Path::new(name)));
        assert_eq!(scanned.content, text, "{name}");
        assert!(!scanned.has_secrets, "{name}");
    }
}

#[test]
fn known_secret_policy_keeps_public_key_material_regardless_of_filename() {
    let security = ContentSecurity::new();
    let body = "YWJjZGVmZ2hpamtsbW5vcHFyc3R1dnd4eXowMTIzNDU2Nzg5YWJjZGVmZ2hpamts";
    for text in [
        body.to_owned(),
        format!("-----BEGIN CERTIFICATE-----\n{body}\n-----END CERTIFICATE-----\n"),
    ] {
        for name in [
            "public.pem",
            "public.key",
            "public.p8",
            "id_rsa",
            "plain.txt",
        ] {
            let scanned = security.sanitize_text(&text, Some(Path::new(name)));
            assert_eq!(scanned.content, text, "{name}");
            assert_eq!(
                security.sanitize_stored_leaf(&text, Some(name)),
                None,
                "{name}"
            );
        }
    }
}

#[test]
fn known_secret_policy_unverified_rows_do_not_guess_from_base64() {
    let security = ContentSecurity::new();
    let text = "YWJjZGVmZ2hpamtsbW5vcHFyc3R1dnd4eXowMTIzNDU2Nzg5YWJjZGVmZ2hpamts";
    assert_eq!(
        super::super::row_shown_unchecked(&security, text, Some(Path::new("data.txt"))),
        text
    );
}

fn screen_provider_state(policy: &ContentSecurity, state: &mut serde_json::Value) {
    let mut request = serde_json::json!({"state": state.take()});
    policy.sanitize_request_data(&mut request);
    *state = request["state"].take();
}

/// `secretAccessKey` names a secret as `clientSecret` does: in each file kind
/// both hide the same values and leave the same references visible.
#[test]
fn a_secret_access_key_is_judged_as_a_client_secret() {
    let security = ContentSecurity::new();
    let hides = |file: &str, name: &str, value: &str| {
        let text = format!("{name} = {value}\n");
        let shown = security.sanitize_text(&text, Some(std::path::Path::new(file)));
        shown.content != text
    };
    for file in ["a.ts", "a.sh", "a.ini"] {
        for value in [
            "$SecretFromTheStore00",
            "%SecretFromTheStore00%",
            "${SecretFromTheStore00}",
            "<SecretFromTheStore00>",
            "process.env.SECRET_FROM_STORE",
            "{{ SecretFromTheStore00 }}",
            "\"abcde\"",
            "\"abcdefghijklmnopqrstuvwx\"",
        ] {
            assert_eq!(
                hides(file, "secretAccessKey", value),
                hides(file, "clientSecret", value),
                "{file}: {value}"
            );
        }
    }
}

/// Every spelling of the name hides its value, whatever the value's length.
#[test]
fn every_spelling_of_a_secret_access_key_hides_its_value() {
    let security = ContentSecurity::new();
    for name in [
        "secretAccessKey",
        "SecretAccessKey",
        "secret_access_key",
        "secret-access-key",
        "SECRET_ACCESS_KEY",
        "awsSecretAccessKey",
        "aws_secret_access_key",
        "AWS_SECRET_ACCESS_KEY",
    ] {
        for length in [5, 24, 39, 40, 41, 60] {
            let value: String = "Zk82Lmq9Rt5Xw3Bn".chars().cycle().take(length).collect();
            let text = format!("{name}: \"{value}\"\n");
            let shown = security.sanitize_text(&text, Some(std::path::Path::new("a.ts")));
            assert!(!shown.content.contains(&value), "{name}, {length}");
        }
    }
}
