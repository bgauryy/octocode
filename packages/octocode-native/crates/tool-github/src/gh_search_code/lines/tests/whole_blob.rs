//! A listed line whose secrecy only the whole blob shows.
use super::*;

/// A listed line of a private key's body, its armor further than any window
/// from it, is judged with the whole blob: the line alone says nothing of the
/// block it sits in. The lines around the block stay.
#[test]
fn a_listed_key_body_line_is_judged_with_the_whole_blob() {
    let security = octocode_runtime_base::security::ContentSecurity::new();
    let body = "MIIEowIBAAKCAQEAu1SU1LfVLPHCozMxH2Mo4lgOEePzNm0tRgeLezV6ffAt0gun";
    let text = format!(
        "key: |\n  -----BEGIN RSA PRIVATE KEY-----\n{}  {body}\n  -----END RSA PRIVATE KEY-----\nafter: plain\n",
        format!("  {body}\n").repeat(8)
    );
    let hits = scan(
        text.as_bytes(),
        "deploy/key.yaml",
        &[body[40..52].to_owned(), "after".to_owned()],
        "",
        Window::default(),
        &security,
    );
    let FileHits::Lines { lines, .. } = hits else {
        panic!("the blob is read");
    };
    let shown = lines.join("\n");
    assert!(!shown.contains(&body[8..40]), "{lines:?}");
    assert!(shown.contains("after: plain"), "{lines:?}");
}

/// A secret whose name and value sit on different lines is judged with the
/// whole blob, as localFetch judges it: every listed line is that line of the
/// shared sealed view (`source_view::prepare::sealed_view`), at any path.
#[test]
fn a_secret_across_a_line_edge_lists_as_the_sealed_view_shows_it() {
    let security = octocode_runtime_base::security::ContentSecurity::new();
    let blobs = [
        "needle = 1\nAWS_SECRET_ACCESS_KEY=\nwJalrXUtnFEMI/K7MDENG/bPxRfiCYEXAMPLEKEY\n",
        "needle = 1\nheaders = {\"Authorization\":\n  \"Bearer eyJhbGciOiJIUzI1NiJ9.eyJzdWIiOiIxMjM0NTY3ODkwIn0.dozjgNryP4J3jVmNHl0w5N_XgL0n3I9PlFUP0THsR8U\"}\n",
        "needle = 1\napi_key: >\n  sk_live_4eC39HqLyjWDarjtT1zdp7dcXq\n",
    ];
    // Each blob's fake secret value, which no listed line may show.
    let secrets = [
        "wJalrXUtnFEMI/K7MDENG/bPxRfiCYEXAMPLEKEY",
        "dozjgNryP4J3jVmNHl0w5N_XgL0n3I9PlFUP0THsR8U",
        "sk_live_4eC39HqLyjWDarjtT1zdp7dcXq",
    ];
    let mut differ = Vec::new();
    for (index, text) in blobs.iter().enumerate() {
        let path = "src/settings.py";
        let sealed = octocode_tools_shared::source_view::prepare::sealed_view(
            text.as_bytes(),
            std::path::Path::new(path),
            &security,
        )
        .expect("sealed");
        let view: Vec<&str> = sealed.text.lines().collect();
        let hits = scan(
            text.as_bytes(),
            path,
            &["needle".to_owned()],
            "",
            Window {
                before: 0,
                after: 2,
            },
            &security,
        );
        let FileHits::Lines { lines, .. } = hits else {
            panic!("the blob is read");
        };
        assert!(
            !lines.join("\n").contains(secrets[index]),
            "blob {index}: {lines:?}"
        );
        for listed in &lines {
            let row =
                octocode_runtime_base::response::numbered::numbered_row(listed).expect("numbered");
            let (number, shown) = (usize::try_from(row.line).expect("number"), row.text);
            if view.get(number - 1) != Some(&shown) {
                differ.push((
                    index,
                    listed.clone(),
                    view.get(number - 1).map(|line| (*line).to_owned()),
                ));
            }
        }
    }
    assert!(differ.is_empty(), "{differ:#?}");
}

#[test]
fn large_ascii_and_mixed_utf8_blobs_find_exact_hits_without_missing_unicode_lines() {
    let mut ascii_blob = String::new();
    for index in 0..2_000 {
        ascii_blob.push_str(&format!("pub fn filler_{index}() -> usize {{ {index} }}\n"));
    }
    ascii_blob.push_str("pub const TARGET_LIMIT: usize = 512;\n");
    for index in 2_000..4_000 {
        ascii_blob.push_str(&format!("pub fn tail_{index}() -> usize {{ {index} }}\n"));
    }

    let hits = scan(
        ascii_blob.as_bytes(),
        "src/limits.rs",
        &["target_limit".to_owned()],
        "",
        Window::default(),
        &Passthrough,
    );
    let FileHits::Lines {
        matched,
        best,
        total,
        line_count,
        ..
    } = hits
    else {
        panic!("expected matched lines");
    };
    assert_eq!(matched, vec![2001]);
    assert_eq!(best, 2001);
    assert_eq!(total, 1);
    assert_eq!(line_count, 4001);

    let mut mixed_blob = String::from("// header — UTF-8 comment\n");
    for index in 0..500 {
        mixed_blob.push_str(&format!("let row_{index} = {index};\n"));
    }
    mixed_blob.push_str("let α_marker = TARGET_LIMIT;\n");
    let mixed_hits = scan(
        mixed_blob.as_bytes(),
        "src/mixed.rs",
        &["target_limit".to_owned(), "α_marker".to_owned()],
        "find limit",
        Window::default(),
        &Passthrough,
    );
    let FileHits::Lines { matched, total, .. } = mixed_hits else {
        panic!("expected mixed utf8 hit");
    };
    assert_eq!(matched, vec![502]);
    assert_eq!(total, 1);
}

/// A listed line that only repeats a secret the blob names elsewhere hides
/// it, as a read of the file does.
#[test]
fn a_listed_line_hides_a_secret_the_blob_repeats() {
    const VALUE: &str = "Zk82Lmq9Rt5Xw3Bn";
    let security = octocode_runtime_base::security::ContentSecurity::new();
    let text = format!(
        "const apiKey = \"{VALUE}\";\n{}needle(\"{VALUE}\", \"password\");\n",
        "pad();\n".repeat(30)
    );
    let hits = scan(
        text.as_bytes(),
        "src/a.ts",
        &["needle".to_owned()],
        "",
        Window::default(),
        &security,
    );
    let FileHits::Lines {
        lines, redacted, ..
    } = hits
    else {
        panic!("the blob is read");
    };
    let shown = lines.join("\n");
    assert!(!shown.contains(VALUE), "{shown}");
    assert!(
        shown.contains("needle(\"[REDACTED-TOKENASSIGNMENT]\", \"password\")"),
        "{shown}"
    );
    assert_eq!(redacted, 1);
}
