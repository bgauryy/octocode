//! A `::` path pattern matches the path as written: the result counts the
//! longer spellings it left out, once, and leads to the rule listing both.

use super::*;
use octocode_test_support::json_fixture;

const CODE: &str = "structural.pattern.qualified";

/// The qualified notes of a result: its diagnostics beside matches, and on
/// an empty page the hint that says the same (as `{severity, message}`).
fn qualified_notes(out: &serde_json::Value) -> Vec<serde_json::Value> {
    let hints = out["hints"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|hint| {
            hint.as_str()
                .is_some_and(|hint| hint.starts_with("The pattern matches the path as written"))
        })
        .map(|hint| json!({"severity": "info", "message": hint}));
    out["diagnostics"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|diagnostic| diagnostic["code"] == CODE)
        .cloned()
        .chain(hints)
        .collect()
}

/// The one broadenSearch lead's row, if the result offers it.
fn broaden_row(out: &serde_json::Value) -> Option<serde_json::Value> {
    checks::find_related_call(out, "structureSearch", |input| {
        input["queries"][0]["rule"].get("any").is_some()
    })
    .map(|call| call["input"]["queries"][0].clone())
}

fn matched(
    root: &std::path::Path,
    path: &std::path::Path,
    rule: serde_json::Value,
) -> serde_json::Value {
    run(root, json!({"operation":"match","path":path,"rule":rule})).expect("match")
}

/// Rows stay as written; one info diagnostic counts the longer spellings
/// (with the first one's place) and the lead lists both spellings.
#[test]
fn a_qualified_path_counts_its_longer_spellings_once() {
    let root = Fixture::new();
    let dir = root.0.join("src");
    std::fs::create_dir_all(&dir).expect("dir");
    std::fs::write(
        dir.join("a.rs"),
        "fn f() {\n    let a = Mutex::new(None);\n    let b = Mutex::new(None);\n    let c = std::sync::Mutex::new(None);\n}\n",
    )
    .expect("a");
    std::fs::write(
        dir.join("b.rs"),
        "fn g() {\n    let d = sync::Mutex::new(1);\n}\n",
    )
    .expect("b");
    std::fs::write(dir.join("c.rs"), "fn h() {}\n").expect("c");
    let out = matched(
        &root.0,
        &dir,
        json_fixture(r#"{"pattern": "Mutex::new($X)"}"#),
    );
    assert_eq!(out["matchCount"], 2, "{out}");
    let notes = qualified_notes(&out);
    assert_eq!(notes.len(), 1, "{out}");
    assert_eq!(notes[0]["severity"], "info", "{out}");
    let message = notes[0]["message"].as_str().expect("message");
    assert!(
        message.contains("2 more match(es) in 2 file(s)") && message.contains("`Mutex`"),
        "{message}"
    );
    assert!(message.contains("a.rs:4"), "{message}");
    let lead = broaden_row(&out).unwrap_or_else(|| panic!("broadenSearch: {out}"));
    assert_eq!(
        lead["rule"],
        json_fixture(
            r#"{
                "any": [
                    {"pattern": "Mutex::new($X)"},
                    {"pattern": "$QUALIFIER::Mutex::new($X)"}
                ]
            }"#
        ),
        "{lead}"
    );
    octocode_runtime_base::contracts::validate_query("structureSearch", lead.clone())
        .expect("a valid lead row");
    let listed = run(&root.0, lead).expect("lead runs");
    assert_eq!(listed["matchCount"], 4, "{listed}");
    assert!(qualified_notes(&listed).is_empty(), "{listed}");
}

/// No longer spelling in scope: no note and no lead (a note is a fact).
#[test]
fn a_qualified_path_without_longer_spellings_adds_nothing() {
    let root = Fixture::new();
    std::fs::write(
        root.0.join("a.rs"),
        "fn f() {\n    let a = Mutex::new(None);\n}\n",
    )
    .expect("a");
    for pattern in [
        "Mutex::new($X)",
        "$P::Mutex::new($X)",
        "std::sync::Mutex::new($X)",
    ] {
        let out = matched(&root.0, &root.0, json!({"pattern": pattern}));
        assert!(qualified_notes(&out).is_empty(), "{pattern}: {out}");
        assert!(broaden_row(&out).is_none(), "{pattern}: {out}");
    }
}

/// The note belongs to the first page: a match-page continuation repeats
/// neither the note nor its lead.
#[test]
fn a_continuation_page_does_not_repeat_the_note() {
    let root = Fixture::new();
    let body = (0..40)
        .map(|n| format!("    let a{n} = Mutex::new({n});\n"))
        .collect::<String>();
    std::fs::write(
        root.0.join("a.rs"),
        format!("fn f() {{\n{body}    let q = std::sync::Mutex::new(0);\n}}\n"),
    )
    .expect("a");
    let window = 2_000;
    let first = run_window(
        &root.0,
        json!({"operation":"match","path":root.0,"rule":{"pattern":"Mutex::new($X)"}}),
        window,
    )
    .expect("first page");
    assert_eq!(qualified_notes(&first).len(), 1, "{first}");
    let next = first["next"]["nextPage"]["input"]["queries"][0].clone();
    assert!(next.is_object(), "a second match page: {first}");
    let second = run_window(&root.0, next, window).expect("second page");
    assert!(qualified_notes(&second).is_empty(), "{second}");
    assert!(broaden_row(&second).is_none(), "{second}");
}

/// An empty file scope still says where the longer spelling is, beside the
/// syntax-tree lead.
#[test]
fn an_empty_file_scope_names_the_longer_spelling() {
    let root = Fixture::new();
    let file = root.0.join("spawn.rs");
    std::fs::write(
        &file,
        "fn f() {\n    let m = std::sync::Mutex::new(None);\n}\n",
    )
    .expect("file");
    let out = matched(
        &root.0,
        &file,
        json_fixture(r#"{"pattern": "Mutex::new($X)"}"#),
    );
    assert_eq!(out["status"], "empty", "{out}");
    let notes = qualified_notes(&out);
    assert_eq!(notes.len(), 1, "{out}");
    assert!(
        notes[0]["message"].as_str().is_some_and(
            |m| m.contains("1 more match(es) in 1 file(s)") && m.contains("(first: line 2)")
        ),
        "{out}"
    );
    assert!(broaden_row(&out).is_some(), "{out}");
    checks::related_call(&out, "structureSearch", |input| {
        input["queries"][0]["operation"] == "syntaxTree"
    });
    assert!(
        out["diagnostics"]
            .as_array()
            .into_iter()
            .flatten()
            .all(|d| d["code"] != "structural.pattern.exact"),
        "{out}"
    );
}

/// The lead keeps every other matcher the caller set beside the pattern.
#[test]
fn the_lead_keeps_the_callers_other_matchers() {
    let root = Fixture::new();
    std::fs::write(
        root.0.join("a.rs"),
        "fn f() {\n    let a = Mutex::new(1);\n    let b = std::sync::Mutex::new(2);\n}\nstatic M: u8 = sync::Mutex::new(3);\n",
    )
    .expect("a");
    let inside = json_fixture(r#"{"kind": "function_item", "stopBy": "end"}"#);
    let out = matched(
        &root.0,
        &root.0,
        json!({"pattern":"Mutex::new($X)","inside":inside}),
    );
    assert_eq!(out["matchCount"], 1, "{out}");
    let notes = qualified_notes(&out);
    assert_eq!(notes.len(), 1, "{out}");
    assert!(
        notes[0]["message"]
            .as_str()
            .is_some_and(|m| m.contains("1 more match(es)")),
        "{out}"
    );
    let lead = broaden_row(&out).unwrap_or_else(|| panic!("broadenSearch: {out}"));
    assert_eq!(lead["rule"]["inside"], inside, "{lead}");
    assert!(lead["rule"].get("pattern").is_none(), "{lead}");
    let listed = run(&root.0, lead).expect("lead runs");
    assert_eq!(listed["matchCount"], 2, "{listed}");
}

/// A scan its file cap cut never claims a count.
#[test]
fn a_truncated_scan_claims_no_count() {
    let root = Fixture::new();
    for name in ["a.rs", "b.rs"] {
        std::fs::write(
            root.0.join(name),
            "fn f() {\n    let a = Mutex::new(1);\n    let b = std::sync::Mutex::new(2);\n}\n",
        )
        .expect("source");
    }
    let _window = crate::ast_search::scan_window::test_window(1);
    let out = run(
        &root.0,
        json!({"operation":"match","path":root.0,"rule":{"pattern":"Mutex::new($X)"}}),
    )
    .expect("capped");
    assert!(qualified_notes(&out).is_empty(), "{out}");
    assert!(broaden_row(&out).is_none(), "{out}");
}

/// `.` member paths are not namespace qualifications: no note there, and a
/// Java call is not read as a declaration that differs in a modifier.
#[test]
fn member_paths_get_no_qualified_note() {
    let root = Fixture::new();
    std::fs::write(root.0.join("a.js"), "os.path.join(a, b);\n").expect("js");
    let js = matched(
        &root.0,
        &root.0.join("a.js"),
        json_fixture(r#"{"pattern": "path.join($$$A)"}"#),
    );
    assert!(qualified_notes(&js).is_empty(), "{js}");
    let java = root.0.join("java");
    std::fs::create_dir_all(&java).expect("dir");
    std::fs::write(
        java.join("B.java"),
        "class B { void f() { java.util.Collections.sort(y); } }\n",
    )
    .expect("java");
    let out = matched(
        &root.0,
        &java,
        json_fixture(r#"{"pattern": "Collections.sort($X)"}"#),
    );
    assert_eq!(out["status"], "empty", "{out}");
    assert!(qualified_notes(&out).is_empty(), "{out}");
    assert!(
        out["diagnostics"]
            .as_array()
            .into_iter()
            .flatten()
            .all(|d| d["code"] != "structural.pattern.exact"),
        "{out}"
    );
    assert!(broaden_row(&out).is_none(), "{out}");
}

/// A call on a bare name matches the callee as written: the calls that
/// qualify it (a path or a receiver) are counted once, in the files the scan
/// read, and the lead lists every spelling. Modeled on `redact_lines`, whose
/// path-qualified caller a bare-name search once left out without a word.
#[test]
fn a_bare_callee_counts_the_calls_that_qualify_it() {
    let root = Fixture::new();
    let dir = root.0.join("src");
    std::fs::create_dir_all(&dir).expect("dir");
    std::fs::write(
        dir.join("scan.rs"),
        "pub(crate) fn redact_lines(a: u8) {}\nfn f(x: u8) {\n    redact_lines(x);\n}\n#[test]\nfn t() {\n    redact_lines(1);\n}\n",
    )
    .expect("scan");
    std::fs::write(
        dir.join("outline.rs"),
        "fn g(x: u8) {\n    match crate::security::scan::redact_lines(x) {\n        _ => {}\n    }\n    scan::redact_lines(2);\n    other.redact_lines(3);\n    redact_lines_all(4);\n}\n",
    )
    .expect("outline");
    let out = matched(
        &root.0,
        &dir,
        json_fixture(r#"{"pattern": "redact_lines($$$A)"}"#),
    );
    assert_eq!(out["matchCount"], 2, "{out}");
    let notes = qualified_notes(&out);
    assert_eq!(notes.len(), 1, "{out}");
    assert_eq!(notes[0]["severity"], "info", "{out}");
    let message = notes[0]["message"].as_str().expect("message");
    assert!(
        message.contains("3 more match(es) in 1 file(s)")
            && message.contains("`redact_lines`")
            && message.contains("outline.rs:2"),
        "{message}"
    );
    let lead = broaden_row(&out).unwrap_or_else(|| panic!("broadenSearch: {out}"));
    assert_eq!(
        lead["rule"],
        json_fixture(
            r#"{
                "any": [
                    {"pattern": "redact_lines($$$A)"},
                    {"pattern": "$QUALIFIER::redact_lines($$$A)"},
                    {"pattern": "$QUALIFIER.redact_lines($$$A)"}
                ]
            }"#
        ),
        "{lead}"
    );
    octocode_runtime_base::contracts::validate_query("structureSearch", lead.clone())
        .expect("a valid lead row");
    let listed = run(&root.0, lead).expect("lead runs");
    assert_eq!(listed["matchCount"], 5, "{listed}");
    assert!(qualified_notes(&listed).is_empty(), "{listed}");
}

/// The same holds where a qualifier is a receiver: TypeScript counts the
/// calls that name the function through a namespace or an object.
#[test]
fn a_bare_typescript_callee_counts_its_member_calls() {
    let root = Fixture::new();
    std::fs::write(
        root.0.join("a.ts"),
        "export function g(x: number) {\n  format(x);\n  ns.format(x);\n  this.parts.format(x);\n  formatAll(x);\n}\n",
    )
    .expect("a");
    let out = matched(
        &root.0,
        &root.0,
        json_fixture(r#"{"pattern": "format($$$A)"}"#),
    );
    assert_eq!(out["matchCount"], 1, "{out}");
    let notes = qualified_notes(&out);
    assert_eq!(notes.len(), 1, "{out}");
    assert!(
        notes[0]["message"]
            .as_str()
            .is_some_and(|m| m.contains("2 more match(es) in 1 file(s)") && m.contains("a.ts:3")),
        "{out}"
    );
    let lead = broaden_row(&out).unwrap_or_else(|| panic!("broadenSearch: {out}"));
    assert_eq!(
        lead["rule"],
        json_fixture(
            r#"{
                "any": [
                    {"pattern": "format($$$A)"},
                    {"pattern": "$QUALIFIER.format($$$A)"}
                ]
            }"#
        ),
        "{lead}"
    );
    let listed = run(&root.0, lead).expect("lead runs");
    assert_eq!(listed["matchCount"], 3, "{listed}");
}

/// A directory of two grammars spells the longer call once per grammar
/// (a pattern compiles in the grammar it is written in): the count adds
/// both, and the lead is one query per grammar that together list all.
#[test]
fn a_mixed_directory_counts_each_grammars_spelling() {
    let root = Fixture::new();
    std::fs::write(
        root.0.join("a.rs"),
        "fn f() {\n    run(1);\n    a::run(2);\n}\n",
    )
    .expect("rs");
    std::fs::write(
        root.0.join("b.ts"),
        "function g() {\n  run(1);\n  ns.run(2);\n}\n",
    )
    .expect("ts");
    let out = matched(&root.0, &root.0, json_fixture(r#"{"pattern": "run($X)"}"#));
    assert_eq!(out["matchCount"], 2, "{out}");
    let notes = qualified_notes(&out);
    assert_eq!(notes.len(), 1, "{out}");
    assert!(
        notes[0]["message"]
            .as_str()
            .is_some_and(|m| m.contains("2 more match(es) in 2 file(s)")),
        "{out}"
    );
    let call = checks::find_related_call(&out, "structureSearch", |input| {
        input["queries"][0]["rule"].get("any").is_some()
    })
    .unwrap_or_else(|| panic!("broadenSearch: {out}"));
    let rows = call["input"]["queries"].as_array().expect("queries");
    assert_eq!(rows.len(), 2, "{call}");
    let mut listed = 0;
    for row in rows {
        octocode_runtime_base::contracts::validate_query("structureSearch", row.clone())
            .expect("a valid lead row");
        listed += run(&root.0, row.clone()).expect("lead runs")["matchCount"]
            .as_u64()
            .expect("count");
    }
    assert_eq!(listed, 4, "{call}");
}
