use super::*;

#[test]
fn missing_content_is_not_an_empty_file() {
    for encoding in ["base64", "utf-8"] {
        let result = decode_content(Some(encoding), None);
        assert!(
            matches!(result, Err(error) if error.kind == ProviderErrorKind::Decode),
            "missing {encoding} content must be a decode failure"
        );
    }
}

#[test]
fn explicitly_empty_content_is_an_empty_file() {
    for encoding in ["base64", "utf-8"] {
        assert_eq!(
            decode_content(Some(encoding), Some(String::new())).expect("empty file"),
            Vec::<u8>::new()
        );
    }
}

#[test]
fn a_submodule_marker_takes_precedence_over_the_file_type() {
    for kind in ["file", "submodule"] {
        let body = serde_json::to_vec(&serde_json::json!({
            "type": kind,
            "submodule_git_url": "https://github.com/acme/dependency.git",
            "sha": "0123456789abcdef0123456789abcdef01234567"
        }))
        .expect("payload");
        let result = parse_content_payload(&body, "vendor/dependency");
        assert!(
            matches!(result, Err(error) if error.reason == Some(crate::ProviderErrorReason::Submodule)),
            "{kind} entry with a submodule URL must not be read as a file"
        );
    }
}

#[test]
fn a_null_submodule_url_does_not_reclassify_a_regular_file() {
    let body = br#"{"type":"file","submodule_git_url":null,"encoding":"base64","content":"aGk="}"#;
    let payload = parse_content_payload(body, "hi.rs").expect("a file");
    assert_eq!(
        decode_content(payload.encoding.as_deref(), payload.content).expect("content"),
        b"hi"
    );
}

#[test]
fn a_link_target_is_read_from_the_links_directory() {
    let cases = [
        ("env", ".env", Some(".env")),
        ("a/env", ".env", Some("a/.env")),
        ("a/b/link", "../c/./file", Some("a/c/file")),
        ("a/link", "../../x", None),
        ("link", "/etc/passwd", None),
        ("a/link", "..", None),
        ("a/link", "b//c", Some("a/b/c")),
    ];
    for (link, target, resolved) in cases {
        assert_eq!(
            resolve_link_target(link, target).as_deref(),
            resolved,
            "{link} -> {target}"
        );
    }
}

#[test]
fn a_symlink_answer_names_its_target() {
    let body = br#"{"type":"symlink","target":"../real.txt","sha":"0123456789abcdef0123456789abcdef01234567"}"#;
    let error = parse_content_payload(body, "a/link")
        .err()
        .expect("a link is no file");
    // The repository path it reaches: what a read names instead.
    assert!(error.message.contains("\"real.txt\""), "{}", error.message);
}

#[test]
fn base64_accepts_only_line_wrapping_and_preserves_binary_bytes() {
    for encoded in ["AP+A", "A\rP+\r\nA\n"] {
        assert_eq!(
            decode_content(Some("base64"), Some(encoded.to_owned())).unwrap(),
            [0, 255, 128]
        );
    }
    for invalid in ["AP +A", "AP\t+A", "AP-A", "AP?A"] {
        assert_eq!(
            decode_content(Some("base64"), Some(invalid.to_owned()))
                .unwrap_err()
                .kind,
            ProviderErrorKind::Decode
        );
    }
}

#[test]
fn an_array_body_is_a_directory_even_with_leading_whitespace() {
    for body in [&b"[]"[..], b" \n[{\"name\":\"a\"}]", b"[1,\"x\",null]"] {
        let error = parse_content_payload(body, "src").err().expect("directory");
        assert_eq!(error.kind, ProviderErrorKind::Validation);
    }
}

#[test]
fn malformed_json_and_wrong_shapes_are_decode_failures() {
    for body in [
        &b"[1,"[..],
        b"{\"type\":",
        b"\"text\"",
        b"",
        b"{\"type\":3}",
    ] {
        let error = parse_content_payload(body, "f").err().expect("decode");
        assert_eq!(error.kind, ProviderErrorKind::Decode);
    }
}

#[test]
fn unknown_fields_are_ignored_and_a_large_file_payload_decodes() {
    let content = "QUJD".repeat(250_000);
    let body = serde_json::to_vec(&serde_json::json!({
        "type": "file", "encoding": "base64", "content": content, "extra": {"a": [1, 2]}
    }))
    .expect("body");
    let payload = parse_content_payload(&body, "big").expect("file");
    assert_eq!(payload.content.as_deref().map(str::len), Some(1_000_000));
}

/// Parse cost of the retired `Value` tree against the typed path.
#[test]
fn typed_parse_is_not_slower_than_the_value_tree() {
    use std::time::Instant;
    let bodies: Vec<Vec<u8>> = (0..1000)
        .map(|index| {
            serde_json::to_vec(&serde_json::json!({
                "type": "file", "encoding": "base64", "size": index,
                "sha": "0123456789abcdef0123456789abcdef01234567",
                "content": "QUJD".repeat(64), "name": format!("f{index}.rs"),
                "path": format!("src/f{index}.rs"), "url": "https://api.github.com/x",
                "_links": {"self": "a", "git": "b", "html": "c"}
            }))
            .expect("row")
        })
        .collect();
    let total: usize = bodies.iter().map(Vec::len).sum();
    let run = |typed: bool| {
        let start = Instant::now();
        for _ in 0..5 {
            for body in &bodies {
                if typed {
                    let _: ContentPayload = serde_json::from_slice(body).expect("typed");
                } else {
                    let value: serde_json::Value = serde_json::from_slice(body).expect("value");
                    let _: ContentPayload = serde_json::from_value(value).expect("typed");
                }
            }
        }
        start.elapsed()
    };
    let (value_time, typed_time) = (run(false), run(true));
    eprintln!(
        "B164 bench: {total} bytes x5; Value+from_value {value_time:?}, typed {typed_time:?}"
    );
    assert!(typed_time <= value_time * 2);
}
