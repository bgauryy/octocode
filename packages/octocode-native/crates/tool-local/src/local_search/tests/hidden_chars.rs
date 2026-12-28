//! A page whose hit text holds invisible characters says so once, with the
//! file and line; the hit text stays exact.
use super::*;

/// Searches `src`, a folder of the workspace `root`.
fn search(root: &std::path::Path) -> serde_json::Value {
    let (policy, security) = policy_for(root);
    let request = ls_query(
        serde_json::json!({"path": root.join("src").to_string_lossy(), "matchString": ["needle"]}),
        None,
    );
    search_in(&request, &policy, &security, None)
        .expect("search")
        .to_row()
        .expect("row")
}

#[test]
fn a_hit_with_a_bidi_control_warns_and_stays_exact_while_emoji_do_not() {
    let root = tempfile::tempdir().expect("fixture");
    let hidden = "needle \u{202E}reversed\n";
    fs::create_dir(root.path().join("src")).expect("fixture");
    fs::write(root.path().join("src/evil.txt"), format!("a\n{hidden}")).expect("fixture");
    let row = search(root.path());
    let warnings = row["warnings"].to_string();
    assert!(warnings.contains("Hidden characters"), "{row}");
    // The path is the one the row states, so a reader opens it as written.
    assert!(warnings.contains("at src/evil.txt:2."), "{row}");
    assert!(row.to_string().contains("\\u202e") || row.to_string().contains('\u{202E}'));

    let clean = tempfile::tempdir().expect("fixture");
    fs::create_dir(clean.path().join("src")).expect("fixture");
    fs::write(
        clean.path().join("src/ok.txt"),
        "needle 👨\u{200D}👩\u{200D}👧 \u{2764}\u{FE0F} 🇫🇷\n",
    )
    .expect("fixture");
    let row = search(clean.path());
    assert!(!row.to_string().contains("Hidden characters"), "{row}");
}
