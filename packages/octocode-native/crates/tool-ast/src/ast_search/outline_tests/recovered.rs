//! Recovered parses: one note per file that could hide a declaration.

use super::*;
use octocode_test_support::json_fixture;

#[test]
fn flow_js_symbols_list_hooks_and_mark_a_recovered_parse_partial() {
    let root = Fixture::new();
    let source = root.0.join("Hooks.js");
    std::fs::write(
        &source,
        "// @flow\nimport type {D} from 'd';\ntype Dispatch<A> = A => void;\n\
         export function useState<S>(init: (() => S) | S): [S, Dispatch<S>] {\n  if (x) {\n    y();\n  }\n  return z;\n}\n\
         export function useRef<T>(v: T): {current: T} {\n  if (x) {\n    y();\n  }\n  return z;\n}\n",
    )
    .expect("source");
    let out = run(&root.0, json!({"operation":"symbols","path":source})).expect("symbols");
    let names = outline_names(&out["symbols"]);
    assert!(
        names.contains(&"useState") && names.contains(&"useRef"),
        "{out}"
    );
    assert!(!names.contains(&"if"), "{out}");
    let recovered = out["diagnostics"].as_array().is_some_and(|ds| {
        ds.iter().any(|d| {
            d["message"].as_str().is_some_and(|m| {
                m.starts_with("parsed with syntax errors; declarations there may be missing")
            })
        })
    });
    // A recovered parse is a partial inventory, never a complete one.
    assert!(
        recovered,
        "the Flow type alias forces a recovered parse: {out}"
    );
    assert_eq!(out["isPartial"], json!(true), "{out}");
    // A partial page without `next` still names why it is partial.
    assert_eq!(
        out["partialReasons"],
        json_fixture(r#"["parseRecovered"]"#),
        "{out}"
    );
}

/// A parse-recovery note repeated by several files that list declarations
/// is one counted entry naming every file, not one entry per file.
#[test]
fn symbols_count_one_recovery_note_across_files_that_list_declarations() {
    let root = Fixture::new();
    for index in 1..=3 {
        root.write(
            &format!("f{index}.rs"),
            format!("fn foo_{index}() {{}}\nfn caller() {{ foo_{index}(; }}\n"),
        );
    }
    let out = run(
        &root.0,
        json!({"operation":"symbols","path":root.0,"symbolFilter":{"terms":["foo_"]}}),
    )
    .expect("symbols");
    let diagnostics = out["diagnostics"].as_array().expect("diagnostics");
    assert_eq!(diagnostics.len(), 1, "{out}");
    let message = diagnostics[0]["message"].as_str().expect("message");
    assert!(
        message.starts_with("parsed with syntax errors; declarations there may be missing"),
        "{out}"
    );
    assert!(message.ends_with("(3 files)"), "{out}");
    let mut files = diagnostics[0]["files"]
        .as_array()
        .expect("files")
        .iter()
        .filter_map(|file| file["path"].as_str())
        .map(|path| path.rsplit('/').next().unwrap_or(path).to_owned())
        .collect::<Vec<_>>();
    files.sort();
    assert_eq!(files, ["f1.rs", "f2.rs", "f3.rs"], "{out}");
    assert_eq!(
        out["partialReasons"],
        json_fixture(r#"["parseRecovered"]"#),
        "{out}"
    );
}

/// Files whose parse-recovery notes share a message share one counted
/// entry with every path, and a text search completes the name lookup the
/// recovered parses may have missed.
#[test]
fn symbols_group_recovery_notes_of_files_without_a_listed_declaration() {
    let root = Fixture::new();
    root.write("a.rs", "fn sdsnewlen() {}\n");
    for file in ["b.rs", "c.rs"] {
        std::fs::write(root.0.join(file), "fn caller() { sdsnewlen(; }\n").expect("broken");
    }
    let out = run(
        &root.0,
        json!({"operation":"symbols","path":root.0,"symbolFilter":{"terms":["sdsnewlen"]}}),
    )
    .expect("symbols");
    let diagnostics = out["diagnostics"].as_array().expect("diagnostics");
    assert_eq!(diagnostics.len(), 1, "{out}");
    assert!(diagnostics[0].get("path").is_none(), "{out}");
    let files = diagnostics[0]["files"].as_array().expect("files");
    assert_eq!(files.len(), 2, "{out}");
    assert!(files.iter().all(|file| file["path"].is_string()), "{out}");
    assert!(
        diagnostics[0]["message"].as_str().is_some_and(
            |m| m.starts_with("parsed with syntax errors; declarations there may be missing")
        ),
        "{out}"
    );
    assert_eq!(out["isPartial"], true, "{out}");
    let lead =
        octocode_runtime_base::test_support::checks::related_call(&out, "localSearch", |_| true);
    assert_eq!(lead["tool"], "localSearch", "{out}");
    assert_eq!(
        lead["input"]["queries"][0]["matchString"],
        json_fixture(r#"["sdsnewlen"]"#),
        "{out}"
    );
}

/// A recovered parse can hide a declaration of the queried name only
/// where its syntax errors spell that name. A file that only calls the name
/// in code that parsed keeps no note and leaves the outline complete.
#[test]
fn recovered_notes_only_for_files_whose_errors_spell_the_name() {
    let root = Fixture::new();
    root.write("a.c", "int foo(int x) { return x; }\n");
    // Calls `foo` on a clean line; the syntax error is elsewhere.
    root.write(
        "b.c",
        "int caller(void) { return foo(1); }\n\nint broken( {\n  return 2;\n}\n",
    );
    // The syntax error spells `foo`: a declaration could hide there.
    root.write("c.c", "int user(void) {\n  int foo( = 3;\n}\n");
    let out = run(
        &root.0,
        json!({"operation":"symbols","path":root.0,"symbolFilter":{"terms":["foo"]}}),
    )
    .expect("symbols");
    let diagnostics = out["diagnostics"].as_array().cloned().unwrap_or_default();
    let noted = diagnostics
        .iter()
        .flat_map(|d| {
            d["files"]
                .as_array()
                .cloned()
                .unwrap_or_default()
                .into_iter()
                .map(|file| file["path"].clone())
                .chain(d.get("path").cloned())
        })
        .filter_map(|path| path.as_str().map(str::to_owned))
        .collect::<Vec<_>>();
    assert!(noted.iter().any(|path| path.ends_with("c.c")), "{out}");
    assert!(!noted.iter().any(|path| path.ends_with("b.c")), "{out}");
    assert_eq!(out["isPartial"], true, "{out}");
    // Only b.c's irrelevant note: the outline is complete.
    std::fs::remove_file(root.0.join("c.c")).expect("remove c");
    let out = run(
        &root.0,
        json!({"operation":"symbols","path":root.0,"symbolFilter":{"terms":["foo"]}}),
    )
    .expect("symbols");
    assert!(
        out["diagnostics"].as_array().is_none_or(Vec::is_empty),
        "{out}"
    );
    assert_eq!(out["isPartial"], false, "{out}");
}

/// A name-filtered outline that lists a declaration from a recovered parse
/// cites a partial inventory: the file keeps its note and the page is
/// partial, wherever the syntax error sits. Recovered files that list
/// nothing and whose errors do not spell the name stay out.
#[test]
fn a_recovered_file_that_lists_the_named_declaration_keeps_its_note() {
    let root = Fixture::new();
    for index in 1..=3 {
        root.write(
            &format!("f{index}.rs"),
            format!("pub fn helper{index}() {{}}\nfn broken( {{\n"),
        );
    }
    let out = run(
        &root.0,
        json!({"operation":"symbols","path":root.0,"symbolFilter":{"terms":["helper2"]}}),
    )
    .expect("symbols");
    assert_eq!(
        outline_names(&out["files"][0]["symbols"]),
        ["helper2"],
        "{out}"
    );
    let diagnostics = out["diagnostics"].as_array().expect("diagnostics");
    assert_eq!(diagnostics.len(), 1, "{out}");
    let noted = diagnostics[0].to_string();
    assert!(noted.contains("f2.rs"), "{out}");
    assert!(
        !noted.contains("f1.rs") && !noted.contains("f3.rs"),
        "{out}"
    );
    assert_eq!(out["isPartial"], true, "{out}");
    assert_eq!(
        out["partialReasons"],
        json_fixture(r#"["parseRecovered"]"#),
        "{out}"
    );
}

/// An outline's parse notes say what they leave out of the listing, in its
/// terms: a JavaScript file the oxc parser could not read keeps oxc's
/// reason and says what the tree-sitter outline lacks, never the graph
/// facts (module loads) another tool reads from the same extraction.
#[test]
fn outline_notes_speak_of_declarations_not_graph_facts() {
    let root = Fixture::new();
    root.write(
        "bad.ts",
        "function a( {\n  return 1\n}\nfunction b() { return 2 }\n",
    );
    let out = run(&root.0, json!({"operation":"symbols","path":root.0})).expect("symbols");
    let notes = out["diagnostics"].to_string();
    assert!(!notes.contains("graph facts"), "{out}");
    assert!(!notes.contains("module load"), "{out}");
    assert!(
        notes.contains(
            "its outline comes from tree-sitter and lists no class fields or interface members"
        ),
        "{out}"
    );
}

/// A directory outline that counts files parsed with syntax errors names
/// each at its first error line, where its declarations may be missing.
#[test]
fn a_directory_count_of_recovered_files_names_each_error_line() {
    let root = Fixture::new();
    root.write("a.rs", "fn ok() {}\nfn broken() { let x = ]; }\n");
    root.write("b.rs", "fn fine() {}\n\nfn worse(: u8) {}\n");
    let out = run(&root.0, json!({"operation":"symbols","path":root.0})).expect("symbols");
    let note = out["diagnostics"]
        .as_array()
        .into_iter()
        .flatten()
        .find(|row| {
            row["message"]
                .as_str()
                .is_some_and(|message| message.starts_with("parsed with syntax errors"))
        })
        .unwrap_or_else(|| panic!("a recovered-parse note: {out}"));
    let files = note["files"].as_array().expect("files");
    assert_eq!(files.len(), 2, "{out}");
    for file in files {
        assert!(file["line"].as_u64().is_some_and(|line| line >= 2), "{out}");
    }
}

/// Files that declare `FUNCTIONS` functions each and end in one the parser
/// cannot finish.
const BROKEN: usize = 60;
const FUNCTIONS: usize = 6;

fn broken_files(root: &Fixture) {
    for file in 0..BROKEN {
        let declared: String = (0..FUNCTIONS)
            .map(|index| format!("pub fn declared_{file}_{index}(value: u32) -> u32 {{ value }}\n"))
            .collect();
        root.write(
            &format!("module_{file:02}.rs"),
            format!("{declared}fn broken( {{\n let x =\n"),
        );
    }
}

/// Every file `page`'s diagnostics name as parsed with errors.
fn named_files(page: &serde_json::Value) -> Vec<String> {
    page["diagnostics"]
        .as_array()
        .into_iter()
        .flatten()
        .flat_map(|note| match note["files"].as_array() {
            Some(files) => files
                .iter()
                .filter_map(|file| file["path"].as_str())
                .collect(),
            None => note["path"].as_str().into_iter().collect::<Vec<_>>(),
        })
        .map(str::to_owned)
        .collect()
}

/// The files an outline recovered from are a fact of its scan window, not of
/// a page: a walk names each once, every page still says the outline is
/// partial, and the page that names them holds as many rows as any other.
#[test]
fn a_walk_names_each_recovered_file_once_and_every_page_is_partial() {
    use super::super::paging_tests::{symbol_rows, walk_within};
    // Only the scan window under test may cut a scan, never a loaded clock.
    let _frozen = octocode_engine::scan_budget::freeze_walk_clock();
    let root = Fixture::new();
    broken_files(&root);
    for window in [None, Some(BROKEN as u32 / 3)] {
        let _window = window.map(crate::ast_search::scan_window::test_window);
        let pages = walk_within(
            &root.0,
            json!({"operation":"symbols","path":root.0}),
            symbol_rows,
            8_000,
        );
        let listed = pages.iter().flat_map(symbol_rows).count();
        assert!(listed >= BROKEN * FUNCTIONS, "{window:?}: {listed} rows");
        let named: Vec<String> = pages.iter().flat_map(named_files).collect();
        let distinct: std::collections::BTreeSet<_> = named.iter().collect();
        assert_eq!(distinct.len(), BROKEN, "{window:?}: every broken file");
        assert_eq!(named.len(), BROKEN, "{window:?}: each named once");
        for page in &pages {
            assert!(
                page["partialReasons"]
                    .as_array()
                    .is_some_and(|reasons| reasons.iter().any(|reason| reason == "parseRecovered")),
                "{window:?}: {page}"
            );
        }
        // Full pages: the first, whose scan names its files, and a later one.
        let rows = |page: &serde_json::Value| symbol_rows(page).join("").len();
        if window.is_none() {
            assert!(pages.len() > 2, "{} pages", pages.len());
            assert!(
                rows(&pages[0]) * 4 >= rows(&pages[1]) * 3,
                "{} and {} row characters",
                rows(&pages[0]),
                rows(&pages[1])
            );
        }
    }
}
