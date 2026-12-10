//! `view: "relevance"` quality: tests demoted unless asked for, words held
//! together lifted, shares always summing to the score, and counts kept by a
//! settled stamp read again only while the file stays unchanged.
use super::*;
use serde_json::{Value, json};

/// The implementation says each word once; its test repeats them.
fn redaction_project() -> (
    octocode_runtime_base::test_support::Fixture,
    String,
    PathPolicy,
    ContentSecurity,
) {
    let dir = octocode_runtime_base::test_support::Fixture::new();
    let root = dir.0.as_path().canonicalize().expect("root");
    let noisy = "// secret redaction masked spans\n".repeat(40);
    let files = [
        (
            "crates/security/src/redaction.rs",
            "/// Secret redaction: the masked spans of a secret.\npub fn masked_spans(text: &str) -> String {\n    redact_secret(text)\n}\n".to_owned(),
        ),
        (
            "crates/tool-local/tests/redaction_tests.rs",
            format!("{noisy}// fixture of the test\n"),
        ),
        (
            "crates/net/src/client.rs",
            "pub fn fetch(url: &str) -> String { url.to_owned() }\n".to_owned(),
        ),
    ];
    for (path, text) in files {
        let file = root.join(path);
        fs::create_dir_all(file.parent().expect("parent")).expect("dirs");
        fs::write(file, text).expect("fixture");
    }
    let (policy, security) = policy_for(&root);
    (dir, root.to_string_lossy().into_owned(), policy, security)
}

fn ask(root: &str, words: &str, policy: &PathPolicy, security: &ContentSecurity) -> Value {
    let query = ls_query(
        json!({"path": root, "matchString": [words], "view": "relevance"}),
        None,
    );
    search_in(&query, policy, security, None)
        .expect("relevance row")
        .to_row()
        .expect("row")
}

fn first(row: &Value) -> String {
    row["files"][0]["path"].as_str().expect("path").to_owned()
}

fn assert_shares_sum_to_score(row: &Value) {
    for file in row["files"].as_array().expect("files") {
        let score = file["score"].as_f64().expect("score");
        let sum = file["terms"]
            .as_object()
            .expect("terms")
            .values()
            .map(|share| share.as_f64().expect("share"))
            .sum::<f64>();
        assert!((sum - score).abs() < 0.01, "{file}");
    }
}

#[test]
fn production_code_outranks_a_test_repeating_the_words() {
    let (_dir, root, policy, security) = redaction_project();
    let row = ask(&root, "secret redaction masked spans", &policy, &security);
    assert!(first(&row).ends_with("security/src/redaction.rs"), "{row}");
    assert_shares_sum_to_score(&row);
}

#[test]
fn a_question_about_tests_lifts_the_test_file() {
    let (_dir, root, policy, security) = redaction_project();
    let row = ask(&root, "redaction test fixture", &policy, &security);
    assert!(first(&row).ends_with("redaction_tests.rs"), "{row}");
    assert_shares_sum_to_score(&row);
}

#[test]
fn a_settled_files_kept_counts_follow_its_edits() {
    let (_dir, root, policy, security) = redaction_project();
    octocode_engine::stamp::settle_written_so_far();
    let before = ask(&root, "secret redaction masked spans", &policy, &security);
    let counted = super::super::executor::fresh_counts_on_this_thread();
    let again = ask(&root, "secret redaction masked spans", &policy, &security);
    assert_eq!(again, before);
    assert_eq!(
        super::super::executor::fresh_counts_on_this_thread(),
        counted,
        "a repeat counts no file again"
    );
    fs::write(
        std::path::Path::new(&root).join("crates/net/src/client.rs"),
        "// secret redaction masked spans: secret redaction masked spans\npub fn redaction_secret_masked_spans() {}\n",
    )
    .expect("edit");
    let edited = ask(&root, "secret redaction masked spans", &policy, &security);
    assert!(
        edited["files"]
            .as_array()
            .expect("files")
            .iter()
            .any(|file| file["path"]
                .as_str()
                .is_some_and(|path| path.ends_with("client.rs"))),
        "{edited}"
    );
    assert_shares_sum_to_score(&edited);
}
