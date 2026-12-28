//! `extensions` on a match: the filter a `files` listing runs, beside
//! `include`, `testCode`, `parser` and `parserGlobs`.

use super::*;
use serde_json::Value;

/// A tree whose every file spells `hit(...)`: two Python files (one of them
/// a test), TypeScript, TSX, and names no grammar parses.
fn mixed() -> Fixture {
    let root = Fixture::new();
    root.write("src/a.py", "hit(1)\nhit(2)\n");
    root.write("src/api/b.py", "hit(3)\n");
    root.write("tests/test_c.py", "hit(4)\n");
    root.write("src/d.ts", "hit(5);\n");
    root.write("src/e.tsx", "hit(6);\n");
    root.write("docs/f.md", "hit(7)\n");
    root.write("src/g.foo", "hit(8)\n");
    root
}

fn find(root: &Fixture, extra: Value) -> Value {
    let mut row = json!({"operation": "match", "path": root.0, "rule": {"pattern": "hit($A)"}});
    row.as_object_mut()
        .expect("row")
        .extend(extra.as_object().expect("object").clone());
    run(&root.0, row).unwrap_or_else(|error| panic!("{extra}: {}", error.message))
}

/// The names of the files a page lists, in order.
fn names(out: &Value) -> Vec<String> {
    out["files"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|file| file["path"].as_str())
        .map(|path| octocode_tools_shared::display_name(std::path::Path::new(path)))
        .collect()
}

fn codes(out: &Value) -> Vec<&str> {
    out["diagnostics"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|diagnostic| diagnostic["code"].as_str())
        .collect()
}

/// The query of the row's first related lead.
fn related(out: &Value) -> Value {
    let query = out["related"][0]["input"]["queries"][0].clone();
    assert!(query.is_object(), "no related lead: {out}");
    query
}

#[test]
fn a_match_reads_only_the_files_of_its_extensions() {
    let root = mixed();
    let out = find(&root, json!({"extensions": ["py"]}));
    assert_eq!(names(&out), ["a.py", "b.py", "test_c.py"], "{out}");
    assert_eq!(out["matchCount"], json!(4), "{out}");
    assert!(codes(&out).is_empty(), "{out}");
    let ranked = find(
        &root,
        json!({
            "extensions": ["py"],
            "view": "countMatches",
            "sort": {"by": "matchCount", "order": "desc"}
        }),
    );
    assert_eq!(names(&ranked), ["a.py", "b.py", "test_c.py"], "{ranked}");
    assert_eq!(ranked["matchCount"], json!(4), "{ranked}");
}

/// A file must pass every filter the row sends: each case names the files
/// left, whichever filter leaves the others out.
#[test]
fn extensions_narrow_beside_every_other_filter() {
    let root = mixed();
    for (extra, kept) in [
        (json!({"extensions": ["ts", "tsx"]}), vec!["d.ts", "e.tsx"]),
        (
            json!({"extensions": ["PY"], "include": ["**/api/**"]}),
            vec!["b.py"],
        ),
        (
            json!({"extensions": ["py"], "exclude": ["**/api/**"]}),
            vec!["a.py", "test_c.py"],
        ),
        (
            json!({"extensions": ["py"], "testCode": "exclude"}),
            vec!["a.py", "b.py"],
        ),
        (
            json!({"extensions": ["py"], "testCode": "only"}),
            vec!["test_c.py"],
        ),
        (
            json!({"extensions": ["py"], "parser": "python"}),
            vec!["a.py", "b.py", "test_c.py"],
        ),
        (
            json!({"extensions": ["tsx"], "parser": "typescript"}),
            vec!["e.tsx"],
        ),
        // A name `parserGlobs` maps is read only when its extension passes.
        (
            json!({"extensions": ["foo"], "parserGlobs": {"python": ["*.foo"]}}),
            vec!["g.foo"],
        ),
        (
            json!({"extensions": ["py"], "parserGlobs": {"python": ["*.foo"]}, "testCode": "exclude"}),
            vec!["a.py", "b.py"],
        ),
    ] {
        let out = find(&root, extra.clone());
        assert_eq!(names(&out), kept, "{extra}: {out}");
        assert!(codes(&out).is_empty(), "{extra}: {out}");
        assert!(out["warnings"].is_null(), "{extra}: {out}");
    }
}

/// An extension no grammar parses reads no file and says so, on an answer
/// with matches too: an empty list alone would read as "no match there".
#[test]
fn an_extension_without_a_grammar_is_named() {
    let root = mixed();
    let empty = find(&root, json!({"extensions": ["md"]}));
    assert_eq!(empty["status"], "empty", "{empty}");
    assert_eq!(empty["filesScanned"], json!(0), "{empty}");
    assert_eq!(
        codes(&empty),
        ["structural.language.unsupported"],
        "{empty}"
    );
    let message = empty["diagnostics"][0]["message"]
        .as_str()
        .expect("message");
    assert!(message.contains(".md"), "{message}");
    let beside = find(&root, json!({"extensions": ["md", "ts"]}));
    assert_eq!(names(&beside), ["d.ts"], "{beside}");
    assert_eq!(
        codes(&beside),
        ["structural.language.unsupported"],
        "{beside}"
    );
    let message = beside["diagnostics"][0]["message"]
        .as_str()
        .expect("message");
    assert!(
        message.contains(".md") && !message.contains(".ts"),
        "{message}"
    );
}

/// `parser` reads one grammar's files, so an extension of another leaves
/// nothing to read: the answer names the two that disagree and leads to the
/// grammar the extension has.
#[test]
fn an_extension_parser_does_not_read_is_named_with_its_grammar() {
    let root = mixed();
    let out = find(&root, json!({"extensions": ["ts"], "parser": "python"}));
    assert_eq!(out["status"], "empty", "{out}");
    let message = out["diagnostics"][0]["message"].as_str().expect("message");
    assert!(
        message.contains(".ts") && message.contains("python"),
        "{message}"
    );
    let repair = related(&out);
    assert_eq!(repair["parser"], "typescript", "{repair}");
    assert_eq!(repair["extensions"], json!(["ts"]), "{repair}");
}

/// No file of a readable extension under `path` is no fact about the rule:
/// the answer says nothing was searched and leads to the scope without the
/// filter, as a `files` listing does.
#[test]
fn an_extension_no_file_has_searches_nothing_and_leads_past_itself() {
    let root = mixed();
    let single = root.0.join("src/d.ts");
    for row in [
        json!({"extensions": ["go"]}),
        json!({"extensions": ["go"], "include": ["src/**"]}),
        json!({"extensions": ["py"], "path": single}),
    ] {
        let out = find(&root, row.clone());
        assert_eq!(out["status"], "empty", "{row}: {out}");
        assert!(names(&out).is_empty(), "{row}: {out}");
        let hint = out["hints"][0].as_str().expect("hint");
        assert!(
            hint.starts_with("Nothing searched") && hint.contains("extensions"),
            "{row}: {hint}"
        );
        let broader = related(&out);
        assert!(broader["extensions"].is_null(), "{row}: {broader}");
        assert_eq!(broader["include"], row["include"], "{row}: {broader}");
        assert_eq!(broader["rule"], json!({"pattern": "hit($A)"}), "{row}");
    }
}

/// A single file whose extension passes is read as without the filter.
#[test]
fn a_single_file_of_the_extension_is_searched() {
    let root = mixed();
    let path = root.0.join("src/d.ts");
    let plain = find(&root, json!({"path": path}));
    let filtered = find(&root, json!({"path": path, "extensions": ["ts"]}));
    assert_eq!(filtered["files"], plain["files"], "{filtered}");
    assert_eq!(filtered["matchCount"], json!(1), "{filtered}");
}

/// What the walk skipped is disclosed only where the filter would read it.
#[test]
fn a_skipped_file_is_disclosed_only_when_its_extension_passes() {
    let root = mixed();
    std::fs::create_dir_all(root.0.join(".git")).expect("repository");
    root.write(".gitignore", "gone.py\n");
    root.write("src/gone.py", "hit(9)\n");
    let shown = |extensions: Value| {
        find(&root, json!({"extensions": extensions}))["skippedPaths"].to_string()
    };
    assert!(shown(json!(["py"])).contains("gone.py"));
    assert!(!shown(json!(["ts"])).contains("gone.py"));
}

/// Every page of a walk keeps the filter. A later window is refused once the
/// filter puts another file before it, and a page of one ranked set once the
/// filter is another at all.
#[test]
fn every_page_keeps_the_extensions_it_started_with() {
    let root = mixed();
    for (row, moved) in [
        (json!({"limit": 1}), json!(["ts", "tsx"])),
        (
            json!({"limit": 1, "view": "countMatches", "sort": {"by": "matchCount", "order": "desc"}}),
            json!(["py", "go"]),
        ),
    ] {
        let mut first_row = row.clone();
        first_row["extensions"] = json!(["py"]);
        let first = find(&root, first_row);
        let next = first["next"]["nextPage"]["input"]["queries"][0].clone();
        assert_eq!(next["extensions"], json!(["py"]), "{first}");
        let mut seen = names(&first);
        let rest = run(&root.0, next.clone()).expect("page 2");
        assert!(!names(&rest).is_empty(), "{rest}");
        seen.extend(names(&rest));
        assert!(seen.iter().all(|name| name.ends_with(".py")), "{seen:?}");
        let mut other = next;
        other["extensions"] = moved;
        let refused = run(&root.0, other).expect("another filter's page");
        assert_eq!(refused["errorCode"], "staleSnapshot", "{row}: {refused}");
    }
}

/// A pattern that parses in no grammar the filter leaves is refused in
/// that grammar, though another grammar would take it.
#[test]
fn a_pattern_is_checked_in_the_grammars_the_filter_leaves() {
    let root = mixed();
    let row = |extensions: Value| {
        json!({
            "operation": "match", "path": root.0, "extensions": extensions,
            "rule": {"pattern": "const $A = async () => $B"}
        })
    };
    run(&root.0, row(json!(["ts"]))).expect("TypeScript takes it");
    let refused = run(&root.0, row(json!(["py"]))).expect_err("Python does not");
    assert_eq!(
        refused.code,
        ErrorCode::InvalidPattern,
        "{}",
        refused.message
    );
}
