//! What a directory scan holds under name and kind filters, and what an
//! empty name search blames.

use super::*;
use octocode_test_support::json_fixture;

/// A `languageGlobs` refusal keeps its declared code in structureSearch: it reads
/// the engine's typed scan error.
#[test]
fn a_bad_language_glob_is_refused_with_its_declared_code() {
    let root = Fixture::new();
    files(&root.0, 1);
    let (paths, _) = simple_policy(&root.0);
    let canonical = &root.0.canonicalize().expect("root");
    assert!(
        octocode_runtime_base::contracts::validate_query(
            "structureSearch",
            json!({"operation":"symbols","path":root.0,"parserGlobs":{"no-such-grammar":["*.x"]}})
        )
        .is_err()
    );
    let q = query(&root.0, json_fixture(r#"{"parserGlobs": {"cpp": ["["]}}"#));
    let error = outline_directory(&q, canonical.as_path(), &paths, &NeverCancel)
        .err()
        .expect("invalid glob refuses the scan");
    assert_eq!(error.code, ErrorCode::InvalidGlob, "{}", error.message);
}

/// Only declarations whose name can match `symbolName` leave the scan; every
/// parsed file is still counted as scanned.
#[test]
fn a_name_search_retains_only_matching_declarations() {
    let root = Fixture::new();
    files(&root.0, 30);
    let held = scan(
        &query(
            &root.0,
            json_fixture(r#"{"symbolFilter": {"terms": ["Disposable"]}}"#),
        ),
        &root.0,
    );
    assert_eq!(rows(&held), 1, "rows held while scanning");
    assert_eq!(held.files.len(), 1, "files held while scanning");
    assert_eq!(held.scanned, 30, "every parsed file is counted");
}

/// A `kinds` filter drops other kinds before they are held.
#[test]
fn a_kind_search_retains_only_the_asked_kinds() {
    let root = Fixture::new();
    files(&root.0, 30);
    let held = scan(
        &query(&root.0, json_fixture(r#"{"symbolKinds": ["class"]}"#)),
        &root.0,
    );
    assert_eq!(rows(&held), 31, "30 Widget classes and Disposable");
    assert_eq!(held.scanned, 30);
}

/// With a name, a declaration of another kind is held only when its name
/// equals an entry (it keeps that entry exact); one that merely contains the
/// text is dropped like any other kind.
#[test]
fn a_kind_and_name_search_holds_only_equal_names_of_other_kinds() {
    let root = Fixture::new();
    files(&root.0, 30);
    let off_kind =
        |outline: &Outline| -> usize { outline.files.iter().map(|file| file.off_kind.len()).sum() };
    let exact = scan(
        &query(
            &root.0,
            json_fixture(
                r#"{
                    "symbolKinds": ["function"],
                    "symbolFilter": {"terms": ["Disposable"]}
                }"#,
            ),
        ),
        &root.0,
    );
    assert_eq!((rows(&exact), off_kind(&exact)), (0, 1));
    let substring = scan(
        &query(
            &root.0,
            json_fixture(
                r#"{
                    "symbolKinds": ["function"],
                    "symbolFilter": {"terms": ["Dispos"]}
                }"#,
            ),
        ),
        &root.0,
    );
    assert_eq!((rows(&substring), off_kind(&substring)), (0, 0));
    assert!(substring.files.is_empty(), "no file contributes");
}

/// An empty outline whose files the walk reached claims nothing hides behind
/// skipped paths: the scanned files are not "behind" anything.
#[test]
fn an_empty_name_search_does_not_blame_files_it_scanned() {
    let root = Fixture::new();
    files(&root.0, 5);
    let out = empty_outline(
        &root.0,
        json_fixture(r#"{"symbolFilter": {"terms": ["zzNoSuchSymbol"]}}"#),
    );
    assert_eq!(out["status"], "empty", "{out}");
    assert_eq!(out["filesScanned"], 5, "{out}");
    checks::assert_absent(&out["warnings"], "skipped paths");
    assert!(out["next"].get("includeSkipped").is_none(), "{out}");
}

/// A hidden directory is named by itself, apart from the files the scan
/// reached.
#[test]
fn an_empty_name_search_names_only_the_hidden_paths() {
    let root = Fixture::new();
    files(&root.0, 5);
    std::fs::create_dir_all(root.0.join(".cfg")).expect("dir");
    root.write(".cfg/hidden.ts", "export const zzNeedle = 1;\n");
    let out = empty_outline(
        &root.0,
        json_fixture(r#"{"symbolFilter": {"terms": ["zzNeedle"]}}"#),
    );
    assert_eq!(out["status"], "empty", "{out}");
    crate::ast_search::test_rows::assert_unsearched(
        &out,
        &[octocode_tools_shared::empty_walk::Cause::Hidden],
    );
    assert!(out["skippedPaths"].to_string().contains(".cfg"), "{out}");
}

/// A trait's required method (no body) is a declaration a name search
/// finds, not a false "0 declarations".
#[test]
fn a_name_search_finds_a_body_less_trait_method() {
    let root = Fixture::new();
    root.write(
        "judge.rs",
        "pub trait Judge {\n    fn identity(&self) -> u8;\n    fn project(&self) {}\n}\n",
    );
    let out = empty_outline(
        &root.0,
        json_fixture(r#"{"symbolFilter": {"terms": ["identity"]}}"#),
    );
    assert_ne!(out["status"], "empty", "{out}");
    assert!(
        out.to_string().contains("\"symbolName\":\"identity\""),
        "{out}"
    );
}

/// `parser` names one file's grammar: a directory reads each file by
/// `parserGlobs`, else its extension, and says it did not apply `parser`
/// instead of accepting it silently.
#[test]
fn a_directory_outline_says_it_did_not_apply_parser() {
    let root = Fixture::new();
    std::fs::write(root.0.join("a.ts"), "export function a() {}\n").expect("ts");
    std::fs::write(root.0.join("b.rs"), "pub fn b() {}\n").expect("rs");
    let out = empty_outline(&root.0, json_fixture(r#"{"parser": "rust"}"#));
    let notes = out["notices"].to_string();
    assert!(
        notes.contains("parser \\\"rust\\\" applies to one file"),
        "{out}"
    );
    let file = empty_outline(&root.0.join("b.rs"), json_fixture(r#"{"parser": "rust"}"#));
    assert!(file.get("notices").is_none(), "{file}");
    let plain = empty_outline(&root.0, json!({}));
    assert!(plain.get("notices").is_none(), "{plain}");
}

/// A term that matched no declaration while others did says so on page 1:
/// the listing alone reads as if every term found some.
#[test]
fn a_term_that_matched_nothing_says_so() {
    let root = Fixture::new();
    root.write(
        "lib.ts",
        "export function alpha() {}\nexport function beta() {}\n",
    );
    let out = crate::ast_search::test_rows::run(
        &root.0,
        json!({"operation":"symbols","path":root.0.join("lib.ts"),"symbolFilter":{"terms":["alpha","gamma"]}}),
    )
    .expect("symbols");
    assert!(out.to_string().contains("alpha"), "{out}");
    let warnings = out["warnings"].to_string();
    assert!(
        warnings.contains("symbolFilter matched no declaration for: gamma"),
        "{out}"
    );
    assert!(!warnings.contains("alpha"), "{out}");
}
