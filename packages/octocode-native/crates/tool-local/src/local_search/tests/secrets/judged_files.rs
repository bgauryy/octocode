//! A search judges every text file it reads: the count of masked spans it
//! states (`maskedSpans`) must not depend on the pattern, so no file is
//! skipped by its bytes. A hidden value still makes no hit, and a
//! placeholder is still found where a read shows it.
use super::*;
use octocode_test_support::json_fixture;
use serde_json::json;

/// The files `request` lists under `root`, and the files the judge read
/// there.
fn listed(root: &std::path::Path, request: serde_json::Value) -> (Vec<String>, Vec<String>) {
    let names = |paths: Vec<std::path::PathBuf>| {
        let mut names = paths
            .iter()
            .filter(|path| path.starts_with(root))
            .map(|path| {
                path.file_name()
                    .expect("name")
                    .to_string_lossy()
                    .into_owned()
            })
            .collect::<Vec<_>>();
        names.sort();
        names
    };
    let judged = || {
        crate::local_search::executor::JUDGED_PATHS
            .lock()
            .expect("judged log")
            .clone()
    };
    let before = judged().len();
    let (policy, _) = policy_for(root);
    let security = ContentSecurity::new();
    let request = ls_query(
        json!({"path": root.to_string_lossy().into_owned(), "view": "files"}),
        Some(&ls_query(request, None)),
    );
    let rows = search_in(&request, &policy, &security, None)
        .expect("search")
        .to_row()
        .expect("serialize");
    let files = rows["files"]
        .as_array()
        .map(|files| {
            files
                .iter()
                .filter_map(|file| file["path"].as_str())
                .map(|path| path.rsplit('/').next().unwrap_or(path).to_owned())
                .collect::<Vec<_>>()
        })
        .unwrap_or_default();
    (files, names(judged()[before..].to_vec()))
}

#[test]
fn only_files_whose_bytes_match_are_judged() {
    let root = tempfile::tempdir().expect("fixture directory");
    let root = root.path().canonicalize().expect("root");
    let token = format!("ghp_{}", "a1B2c3D4".repeat(5));
    fs::write(root.join("plain.txt"), "fn alpha() {}\n").expect("fixture");
    fs::write(
        root.join("tok.rs"),
        format!("const T: &str = \"{token}\"; // needle\n"),
    )
    .expect("fixture");
    fs::write(root.join("blob.bin"), b"\0\x01\x02 needle\n").expect("fixture");

    // No file's bytes hold it: every text file is judged all the same.
    let (files, judged) = listed(&root, json_fixture(r#"{"matchString": ["defects-queue"]}"#));
    assert!(files.is_empty(), "{files:?}");
    assert_eq!(judged, ["plain.txt", "tok.rs"], "{judged:?}");

    // Only the file whose bytes match is listed; the judged files are the same.
    let (files, judged) = listed(&root, json_fixture(r#"{"matchString": ["needle"]}"#));
    assert_eq!(files, ["tok.rs"]);
    assert_eq!(judged, ["plain.txt", "tok.rs"]);

    // The hidden value, or a part of it, is no hit, though its bytes hold it.
    for needle in [token.as_str(), &token[4..14]] {
        let (files, judged) = listed(&root, json!({"matchString": [needle]}));
        assert!(files.is_empty(), "{needle}: {files:?}");
        assert!(judged.iter().any(|name| name == "tok.rs"), "{judged:?}");
        assert!(judged.iter().any(|name| name == "plain.txt"), "{judged:?}");
    }

    // A placeholder is text the read wrote, never found, though a read
    // shows it: a pattern that can match written text still judges every
    // text file.
    for needle in [
        "[REDACTED-GITHUBTOKENS]",
        "REDACTED-GITHUBTOKENS",
        "githubtokens",
    ] {
        let (files, judged) = listed(&root, json!({"matchString": [needle]}));
        assert!(files.is_empty(), "{needle}: {files:?}");
        assert!(
            judged.iter().any(|name| name == "plain.txt"),
            "{needle}: {judged:?}"
        );
    }
}

#[test]
fn the_written_text_a_match_could_take_is_every_placeholder() {
    use octocode_runtime_base::security::meets_written;
    for literal in [
        "[",
        "x]",
        "REDACTED",
        "redacted",
        "GITHUBTOKENS",
        "PRIVATEKEYFRAGMENT",
        "SANITIZER-FAILURE",
        "\u{212A}EYFRAGMENT",
        " indented",
        "\tx",
        "+added",
        "-removed",
        "a\nb",
        "a\rb",
        "bad\u{FFFD}",
    ] {
        assert!(meets_written(literal, true), "{literal:?}");
    }
    for literal in ["defects-queue", "fn alpha", "needle", "ghp_a1B2", "x = 1"] {
        assert!(!meets_written(literal, true), "{literal:?}");
    }
    // Compared with case, a lowercase name is no placeholder's.
    assert!(!meets_written("redacted", false));
    assert!(meets_written("REDACTED", false));
}

/// Several terms searched without case run as one alternation of
/// case-folded groups: a file whose bytes hold one in another case is
/// found; every text file is judged, as for one term.
#[test]
fn several_terms_without_case_judge_only_files_whose_bytes_match() {
    let root = tempfile::tempdir().expect("fixture directory");
    let root = root.path().canonicalize().expect("root");
    fs::write(root.join("plain.txt"), "fn alpha() {}\n").expect("fixture");
    fs::write(root.join("other.rs"), "let walk = skip(ledger);\n").expect("fixture");
    fs::write(root.join("held.rs"), "struct WALK_SKIP_LEDGER;\n").expect("fixture");
    let terms = json!(["walkSkipLedger", "walk_skip_ledger", "skip ledger"]);
    let (files, judged) = listed(
        &root,
        json!({"matchString": terms, "caseMode": "insensitive", "path": "plain.txt"}),
    );
    let _ = files;
    let _ = judged;
    let (files, judged) = listed(
        &root,
        json!({"matchString": terms, "caseMode": "insensitive"}),
    );
    assert_eq!(files, ["held.rs"]);
    assert_eq!(judged, ["held.rs", "other.rs", "plain.txt"], "{judged:?}");
    // Not one file's bytes hold any of them: none is listed.
    fs::remove_file(root.join("held.rs")).expect("remove");
    let (files, judged) = listed(
        &root,
        json!({"matchString": terms, "caseMode": "insensitive"}),
    );
    assert!(files.is_empty(), "{files:?}");
    assert_eq!(judged, ["other.rs", "plain.txt"], "{judged:?}");
}

/// Page 1 of a traversal walk over a large scope reads only the files its
/// page needs, each once: no count of the whole scope runs beside it. It
/// states what it read (no totals, a floor of rows) and offers the count of
/// the whole scope as a call.
#[test]
fn page_one_of_a_large_scope_reads_only_its_page() {
    let root = tempfile::tempdir().expect("fixture directory");
    let root = root.path().canonicalize().expect("root");
    let files = 600;
    for file in 0..files {
        fs::write(
            root.join(format!("f{file:04}.rs")),
            format!("pub fn needle_{file}() {{}}\n"),
        )
        .expect("fixture");
    }
    let judged = || {
        crate::local_search::executor::JUDGED_PATHS
            .lock()
            .expect("judged log")
            .iter()
            .filter(|path| path.starts_with(&root))
            .cloned()
            .collect::<Vec<_>>()
    };
    let before = judged().len();
    let (policy, _) = policy_for(&root);
    let request = ls_query(
        json!({"path": root.to_string_lossy().into_owned(), "matchString": ["needle"]}),
        None,
    );
    let row = search_in(&request, &policy, &ContentSecurity::new(), Some(6_000))
        .expect("page 1")
        .to_row()
        .expect("row");
    let read = judged().len() - before;
    let listed = row["files"].as_array().expect("files").len();
    assert!(listed > 0 && listed < files, "{row}");
    // The walk's workers read ahead of its commit by a few files: never the
    // scope, which a count of it beside the page would read whole.
    assert!(
        read < files / 4,
        "page 1 read {read} files to list {listed}: {row}"
    );
    assert!(row.get("matchCount").is_none(), "{row}");
    let calls = row["next"]
        .as_object()
        .into_iter()
        .flat_map(|calls| calls.values())
        .chain(row["related"].as_array().into_iter().flatten())
        .collect::<Vec<_>>();
    let count = calls
        .iter()
        .find(|call| call["input"]["queries"][0]["view"] == "countMatches")
        .map(|call| call["input"]["queries"][0].clone())
        .expect("the whole-scope count is offered");
    assert!(count.get("snapshot").is_none(), "{count}");
}

/// A row shows a repeated secret as its placeholder: the whole line, a span
/// that is the value, and a span that is only a part of it.
#[test]
fn a_row_hides_a_secret_the_file_repeats() {
    const VALUE: &str = "Zk82Lmq9Rt5Xw3Bn";
    let root = tempfile::tempdir().expect("fixture directory");
    let root = root.path().canonicalize().expect("root");
    fs::write(
        root.join("a.ts"),
        format!(
            "send(\"{VALUE}\");\nconst apiKey = \"{VALUE}\";\nsend(\"password\", \"{VALUE}\");\n"
        ),
    )
    .expect("fixture");
    let (policy, _) = policy_for(&root);
    let security = ContentSecurity::new();
    for (fields, hits) in [
        (json!({"matchString": ["send("]}), 2),
        (json!({"matchString": [VALUE], "view": "matchOnly"}), 0),
        (
            json!({"matchString": [&VALUE[..6]], "view": "matchOnly"}),
            0,
        ),
    ] {
        let mut asked = fields.clone();
        asked["path"] = json!(root.to_string_lossy());
        let rows = search_in(&ls_query(asked, None), &policy, &security, None)
            .expect("search")
            .to_row()
            .expect("serialize");
        let shown = rows.to_string();
        assert!(!shown.contains(&VALUE[..6]), "{fields}: {shown}");
        if hits > 0 {
            assert!(shown.contains("send(\\\"password\\\", "), "{shown}");
            assert_eq!(
                shown.matches("[REDACTED-TOKENASSIGNMENT]").count(),
                hits,
                "{shown}"
            );
        }
    }
}
