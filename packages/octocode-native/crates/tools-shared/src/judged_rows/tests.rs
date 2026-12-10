use super::*;

/// A fake token: no real credential.
fn token() -> String {
    format!("ghp_{}", "abcdefghijklmnopqrstuvwxyz0123456789")
}

/// A kept pass shows exactly what its scan showed, and hides what it
/// hid: the same text at the same path is scanned once, and another
/// text or another path is another judgment.
#[test]
fn a_kept_pass_judges_as_its_scan_did() {
    let security = ContentSecurity::new();
    let root = tempfile::tempdir().expect("fixture");
    let path = root.path().join("src/config.ts");
    let secret = token();
    let source = format!("const a = 1;\nconst key = \"{secret}\";\nconst b = 2;\n");
    let scanned = octocode_runtime_base::security::scanned_on_this_thread;
    let before = scanned();
    let first = judged_text(&source, &path, &security);
    assert_eq!(scanned() - before, source.len(), "scanned once");
    let again = judged_text(&source, &path, &security);
    assert_eq!(
        scanned() - before,
        source.len(),
        "the kept pass scans nothing"
    );
    assert!(first.is_redacted() && again.is_redacted());
    assert_eq!(first.redaction(), again.redaction());
    for judged in [&first, &again] {
        let read = judged.lines(1, 3).expect("the read");
        assert!(!read.contains(&secret), "{read}");
        assert!(
            read.contains("const a = 1;") && read.contains("const b = 2;"),
            "{read}"
        );
        let line = judged.line_span(2, 1).expect("line 2");
        assert!(!judged.cut(line).contains(&secret));
    }
    assert_eq!(first.lines(1, 3), again.lines(1, 3));

    // A clean text keeps nothing and still scans once.
    let clean = "const a = 1;\n";
    let before = scanned();
    for _ in 0..3 {
        assert!(!judged_text(clean, &path, &security).is_redacted());
    }
    assert_eq!(scanned() - before, clean.len());

    // The path is part of what a pass reads; so is the text.
    let before = scanned();
    let other = judged_text(&source, &root.path().join("src/other.ts"), &security);
    assert!(other.is_redacted());
    let longer = format!("{source}const c = 3;\n");
    let changed = judged_text(&longer, &path, &security);
    assert!(!changed.lines(1, 4).expect("the read").contains(&secret));
    assert_eq!(scanned() - before, source.len() + longer.len());
}

#[test]
fn stamped_passes_share_clean_and_redacted_judgments_across_tools_and_invalidate_on_stamp() {
    let security = ContentSecurity::new();
    let root = tempfile::tempdir().expect("fixture");
    let clean_path = root.path().join("clean.rs");
    let secret = token();
    let secret_path = root.path().join("secret.rs");
    let config_path = root.path().join("a.yaml");

    let clean_src = "password: hunter2x\nQUJDREVGR0hJSktMTU5PUFFSU1RVVldYWVo0\nQUJDREVGR0hJSktMTU5PUFFSU1RVVldYWVo1\n";
    let secret_src = format!("pub const TOKEN: &str = \"{secret}\";\n");

    let stamp_one = octocode_engine::stamp::SourceStamp {
        size: clean_src.len() as u64,
        modified_ns: 10_000,
        changed_ns: 10_000,
        inode: 101,
    };
    let scanned = octocode_runtime_base::security::scanned_on_this_thread;

    // 1. `redacted_text_stamped` (localSearch) scans once and populates STAMPED_PASSES.
    let before = scanned();
    assert!(
        redacted_text_stamped(clean_src, &clean_path, Some(stamp_one), &security, None).is_none()
    );
    assert_eq!(scanned() - before, clean_src.len());

    // 2. `judged_text_stamped` (astSearch / lspSearch) and `scanned_whole_stamped`
    //    (localFetch) reuse STAMPED_PASSES with 0 rescanned bytes.
    let before = scanned();
    let ast_judged = judged_text_stamped(clean_src, &clean_path, Some(stamp_one), &security);
    assert!(!ast_judged.is_redacted());
    let fetched = scanned_whole_stamped(clean_src, &clean_path, Some(stamp_one), &security);
    assert_eq!(&*fetched, clean_src);
    assert_eq!(
        scanned() - before,
        0,
        "cross-tool stamped hit must scan 0 bytes"
    );

    // 3. A config assignment never reuses a code identifier's pass, even at the same stamp.
    let before = scanned();
    let config_judged = judged_text_stamped(clean_src, &config_path, Some(stamp_one), &security);
    assert_eq!(scanned() - before, clean_src.len());
    assert!(
        config_judged.is_redacted(),
        "a config password must enforce its own value syntax"
    );
    let config_text = config_judged.lines(1, 3).expect("config read");
    assert!(!config_text.contains("hunter2x"));
    assert!(config_text.contains("QUJDREVGR0hJSktMTU5PUFFSU1RVVldYWVo0"));

    // 4. Redacted file also shares exact redaction across stamped callers and re-validates on stamp change.
    let secret_stamp = octocode_engine::stamp::SourceStamp {
        size: secret_src.len() as u64,
        modified_ns: 20_000,
        changed_ns: 20_000,
        inode: 202,
    };
    let before = scanned();
    let first_secret =
        judged_text_stamped(&secret_src, &secret_path, Some(secret_stamp), &security);
    assert!(first_secret.is_redacted());
    assert_eq!(scanned() - before, secret_src.len());

    let before = scanned();
    let fetched_secret =
        scanned_whole_stamped(&secret_src, &secret_path, Some(secret_stamp), &security);
    assert!(!fetched_secret.contains(&secret));
    assert_eq!(scanned() - before, 0);

    // Modified source at a newer stamp scans fresh bytes instead of serving stale pass.
    let updated_src = "pub const TOKEN: &str = \"harmless\";\n";
    let newer_stamp = octocode_engine::stamp::SourceStamp {
        size: updated_src.len() as u64,
        modified_ns: 30_000,
        changed_ns: 30_000,
        inode: 202,
    };
    let before = scanned();
    let updated_judged =
        judged_text_stamped(updated_src, &secret_path, Some(newer_stamp), &security);
    assert!(!updated_judged.is_redacted());
    assert_eq!(scanned() - before, updated_src.len());
}

#[test]
fn inodeless_stamps_verify_content_digest_on_same_size_same_mtime_overwrite() {
    let security = ContentSecurity::new();
    let root = tempfile::tempdir().expect("fixture");
    let path = root.path().join("inodeless.rs");
    let secret = token();
    let secret_src = format!("pub const TOKEN: &str = \"{secret}\";\n");
    let clean_src = format!(
        "pub const TOKEN: &str = \"{}\";\n",
        "x".repeat(secret.len())
    );
    assert_eq!(clean_src.len(), secret_src.len());

    let inodeless = octocode_engine::stamp::SourceStamp {
        size: clean_src.len() as u64,
        modified_ns: 42_000,
        changed_ns: 32,
        inode: 0,
    };

    // Seed STAMPED_PASSES with the clean source at `inode == 0`.
    assert!(redacted_text_stamped(&clean_src, &path, Some(inodeless), &security, None).is_none());
    assert!(!judged_text_stamped(&clean_src, &path, Some(inodeless), &security).is_redacted());

    // Overwriting with a secret of the exact same byte length and identical
    // inodeless stamp MUST NOT reuse the clean pass and leak the raw secret.
    let redacted = redacted_text_stamped(&secret_src, &path, Some(inodeless), &security, None)
        .expect("secret overwrite must be redacted");
    assert!(redacted.is_redacted());
    assert!(!redacted.lines(1, 1).expect("line 1").contains(&secret));

    let fetched = scanned_whole_stamped(&secret_src, &path, Some(inodeless), &security);
    assert!(!fetched.contains(&secret), "{fetched}");
    assert!(known_settled_lines(&path, inodeless).is_none());
}

#[test]
fn a_stamped_judgment_of_a_read_takes_its_digest_from_the_read() {
    let security = ContentSecurity::new();
    let root = tempfile::tempdir().expect("fixture");
    let path = root.path().join("read_once.rs");
    let bytes = b"pub fn read_once() -> u8 { 1 }\n";
    // No reliable inode: the stamp needs the digest too.
    let stamp = octocode_engine::stamp::SourceStamp {
        size: bytes.len() as u64,
        modified_ns: 20_000,
        changed_ns: 20_000,
        inode: 0,
    };
    let read = octocode_engine::digest::LazyDigest::new(bytes);
    let whole = read.get();
    let text = std::str::from_utf8(bytes)
        .expect("utf-8")
        .strip_suffix('\n')
        .expect("final line break");
    let before = octocode_engine::digest::hashed_bytes();
    assert!(redacted_text_stamped(text, &path, Some(stamp), &security, Some(&read)).is_none());
    assert_eq!(octocode_engine::digest::hashed_bytes() - before, 0);
    assert_eq!(read.get(), whole);
}
