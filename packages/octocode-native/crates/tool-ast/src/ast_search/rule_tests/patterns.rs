//! Patterns: compile errors, exact matching, prefiltered scopes and the
//! leads a miss or a repairable failure offers.

use super::*;
use octocode_test_support::json_fixture;

#[test]
fn structural_zero_is_empty_with_actionable_pattern_guidance() {
    let root = Fixture::new();
    let source = root.0.join("source.ts");
    std::fs::write(&source, "const answer = 42;\n").expect("source");
    let (paths, _) = simple_policy(&root.0);

    let missing = execute_row(
        json!({"operation":"match","path":source,"rule":{"pattern":"let $A = $B"}}),
        &paths,
        &NeverCancel,
    )
    .expect("structural zero");
    assert_eq!(missing["status"], "empty", "{missing}");
    assert!(
        !missing["isPartial"].as_bool().unwrap_or(false),
        "{missing}"
    );
    // The coverage is stated by fields; the node shape is the viewSyntax lead.
    assert!(missing.get("hints").is_none(), "{missing}");
    assert_eq!(
        octocode_runtime_base::test_support::checks::related_call(
            &missing,
            "structureSearch",
            |input| { input["queries"][0]["operation"] == "syntaxTree" }
        )["input"]["queries"][0]["operation"],
        "syntaxTree",
        "{missing}"
    );

    // Trailing punctuation the pattern omits is not required (ast-grep
    // smart strictness).
    for pattern in ["const $A = $B;", "const $A = $B"] {
        let found = execute_row(
            json!({"operation":"match","path":source,"rule":{"pattern":pattern}}),
            &paths,
            &NeverCancel,
        )
        .expect("structural match");
        assert_eq!(found["matchCount"], 1, "{found}");
        assert!(found.get("status").is_none(), "{found}");
    }
}

#[test]
fn an_unparseable_pattern_reports_untagged_text() {
    let root = Fixture::new();
    let source = root.0.join("a.rs");
    std::fs::write(&source, "fn a() {}\n").expect("a");
    for path in [source.clone(), root.0.clone()] {
        let error = run(
            &root.0,
            json!({"operation":"match","path":path,"parser":"rust","rule":{"pattern":"neu("}}),
        )
        .expect_err("invalid pattern");
        assert_eq!(error.code, ErrorCode::InvalidPattern);
        assert!(!error.message.starts_with('['), "{}", error.message);
    }
}

#[test]
fn directory_pattern_that_compiles_in_no_file_is_an_error_not_empty() {
    let root = Fixture::new();
    for name in ["a.rs", "b.rs"] {
        std::fs::write(root.0.join(name), "fn main() {}\n").expect("file");
    }
    let error = run(
        &root.0,
        json!({"operation":"match","path":root.0,"parser":"rust","rule":{"pattern":"fn ???"}}),
    )
    .expect_err("uncompilable pattern must fail loudly");
    assert_eq!(error.code, ErrorCode::InvalidPattern);
}

#[test]
fn patterns_without_metavariables_offer_no_capture_expansion() {
    let root = Fixture::new();
    let source = root.0.join("calls.ts");
    std::fs::write(&source, "oldCall(one);\n").expect("source");
    let out = run(
        &root.0,
        json!({"operation":"match","path":source,"rule":{"pattern":"oldCall(one)"}}),
    )
    .expect("match");
    assert_eq!(
        out["files"][0]["matches"][0],
        json_fixture(r#"{"line": 1, "value": "oldCall(one)"}"#)
    );
    assert!(
        out.get("next")
            .is_none_or(|next| next.get("expandCaptures").is_none()),
        "{out}"
    );
}

/// A declaration pattern means what it spells: one that leaves out a part
/// (Rust visibility, a return type) also matches items that have it, one that
/// spells a part requires it, and the bare form equals its `rule: {pattern}`.
#[test]
fn a_pattern_requires_what_it_spells_and_no_more() {
    let root = Fixture::new();
    let rust = root.0.join("items.rs");
    std::fs::write(
        &rust,
        "pub fn a() -> u8 { 1 }\npub(crate) fn b() {}\nfn c() {}\n",
    )
    .expect("rust");
    let typed = root.0.join("typed.ts");
    std::fs::write(
        &typed,
        "export function typed(a: number): number { return a; }\nexport function untyped(b) { return b; }\n",
    )
    .expect("typed");
    let matched = |path: &PathBuf, query: serde_json::Value| {
        let mut query = query;
        query["operation"] = json!("match");
        query["path"] = json!(path);
        run(&root.0, query).expect("match")
    };
    for (path, pattern, count) in [
        (&rust, "fn $N() { $$$B }", 3),
        (&rust, "pub fn $N() -> $R { $$$B }", 1),
        (&rust, "fn $N() -> $R { $$$B }", 1),
        (&typed, "export function $N($$$A) { $$$B }", 2),
        (&typed, "export function $N($$$A): $R { $$$B }", 1),
    ] {
        let out = matched(path, json!({"rule":{"pattern":pattern}}));
        assert_eq!(out["matchCount"], count, "{pattern}: {out}");
    }
}

/// A declaration pattern that matches nothing while the scope holds
/// declarations of its kind differs from them in a part it spells: a
/// diagnostic counts them and a rule lead lists them (named as the pattern
/// names it). An expression pattern gets neither, and a scope without the kind
/// says how the pattern read and leads to what the scope declares.
#[test]
fn an_exact_declaration_miss_counts_the_kind_and_leads_to_its_rule() {
    let root = Fixture::new();
    let dir = root.0.join("src");
    std::fs::create_dir_all(&dir).expect("dir");
    std::fs::write(
        dir.join("items.rs"),
        "pub(crate) fn a() -> u8 { 1 }\npub(crate) fn b() -> u8 { 2 }\nstruct S;\n",
    )
    .expect("rust");
    std::fs::write(dir.join("more.rs"), "pub fn run() -> u8 { 3 }\n").expect("rust");
    let matched = |path: &PathBuf, pattern: &str| {
        run(
            &root.0,
            json!({"operation":"match","path":path,"rule":{"pattern":pattern}}),
        )
        .expect("match")
    };
    let miss = matched(&dir, "fn $NAME($$$ARGS) -> u16 { $$$BODY }");
    assert_eq!(miss["status"], "empty", "{miss}");
    let note = miss["diagnostics"]
        .as_array()
        .into_iter()
        .flatten()
        .find(|d| d["code"] == "structural.pattern.exact")
        .unwrap_or_else(|| panic!("exact-miss diagnostic: {miss}"));
    assert!(
        note["message"]
            .as_str()
            .is_some_and(|m| m.contains("3 function_item node(s) in 2 file(s)")),
        "{note}"
    );
    let lead = &octocode_runtime_base::test_support::checks::related_call(
        &miss,
        "structureSearch",
        |input| input["queries"][0]["operation"] == "match",
    )["input"]["queries"][0];
    assert_eq!(
        lead["rule"],
        json_fixture(r#"{"kind": "function_item"}"#),
        "{miss}"
    );
    assert!(lead.get("pattern").is_none(), "{lead}");
    octocode_runtime_base::contracts::validate_query("structureSearch", lead.clone())
        .expect("a valid lead row");
    let follow = lead.clone();
    let listed = run(&root.0, follow).expect("lead runs");
    assert_eq!(listed["matchCount"], 3, "{listed}");
    // A named pattern lists only its name.
    let named = matched(&dir.join("more.rs"), "fn run() -> u16 { 3 }");
    let lead = &octocode_runtime_base::test_support::checks::related_call(
        &named,
        "structureSearch",
        |input| input["queries"][0]["operation"] == "match",
    )["input"]["queries"][0];
    assert_eq!(
        lead["rule"],
        json_fixture(
            r#"{
                "kind": "function_item",
                "has": {"kind": "identifier", "regex": "^run$"}
            }"#
        ),
        "{named}"
    );
    // An expression pattern is no declaration: no count, no lead.
    let call = matched(&dir, "$X.unwrap()");
    assert!(call["next"].get("broadenSearch").is_none(), "{call}");
    // A kind the scope lacks: its reading, and what the scope declares.
    let none = matched(&dir, "trait $T { $$$B }");
    let note = none["diagnostics"]
        .as_array()
        .into_iter()
        .flatten()
        .find(|d| d["code"] == "structural.pattern.exact")
        .unwrap_or_else(|| panic!("reading diagnostic: {none}"));
    assert!(
        note["message"]
            .as_str()
            .is_some_and(|m| m.contains("trait_item")),
        "{note}"
    );
    let lead = &octocode_runtime_base::test_support::checks::related_call(
        &none,
        "structureSearch",
        |input| input["queries"][0]["operation"] == "symbols",
    )["input"]["queries"][0];
    octocode_runtime_base::contracts::validate_query("structureSearch", lead.clone())
        .expect("a valid lead row");
    let listed = run(&root.0, lead.clone()).expect("lead runs");
    assert!(
        listed["pagination"]["total"].as_u64() > Some(0)
            || listed["files"].as_array().is_some_and(|f| !f.is_empty()),
        "{listed}"
    );
}

/// A pattern the grammar cannot parse fails before any prefilter: a
/// directory where no file holds the anchor must not report `complete` and
/// empty for `foo(`.
#[test]
fn invalid_pattern_is_an_error_even_when_every_file_is_prefiltered() {
    let root = Fixture::new();
    root.write("a.ts", "const value = 1;\n");
    let error = run(
        &root.0,
        json!({"operation":"match","path":root.0,"parser":"typescript","rule":{"pattern":"foo("}}),
    )
    .expect_err("an unparseable pattern must fail loudly");
    // The response stage attaches the repair hint for this code.
    assert_eq!(error.code, ErrorCode::InvalidPattern, "{error:?}");
}

/// Matches inside a `macro_rules!` template body are listed (no
/// silent omission behind `complete:true`).
#[test]
fn macro_rules_template_bodies_are_listed() {
    let root = Fixture::new();
    root.write("m.rs", "macro_rules! get {\n    ($e:expr) => {\n        config.value.unwrap()\n    };\n}\nfn main() {\n    other.unwrap();\n}\n");
    let out = run(
        &root.0,
        json!({"operation":"match","path":root.0,"parser":"rust","rule":{"pattern":"$X.unwrap()"}}),
    )
    .expect("match");
    let lines = out["files"][0]["matches"]
        .as_array()
        .map(|rows| rows.iter().map(|row| lean_row(row).0).collect::<Vec<_>>())
        .unwrap_or_default();
    assert_eq!(lines, [3, 7], "{out}");
}

/// An empty match counts the files it parsed and leads to one bounded page
/// of the first one's syntax tree, at the line that spells the pattern's
/// anchor, where the pattern's node shape can be compared.
#[test]
fn empty_match_leads_to_syntax_tree() {
    let root = Fixture::new();
    root.write("a.rs", "fn gamma() {}\n\nfn alpha() {\n    beta(1);\n}\n");
    let out = run(
        &root.0,
        json!({"operation":"match","path":root.0,"parser":"rust","rule":{"pattern":"beta($A, $B)"}}),
    )
    .expect("match");
    assert_eq!(out["status"], "empty", "{out}");
    assert_eq!(out["filesScanned"], 1, "{out}");
    let lead = octocode_runtime_base::test_support::checks::related_call(
        &out,
        "structureSearch",
        |input| input["queries"][0]["operation"] == "syntaxTree",
    );
    assert_eq!(lead["tool"], "structureSearch", "{out}");
    let row = &lead["input"]["queries"][0];
    assert_eq!(row["operation"], "syntaxTree", "{out}");
    assert!(
        row["path"]
            .as_str()
            .is_some_and(|path| path.ends_with("a.rs")),
        "{out}"
    );
    assert_eq!(row["line"], 4, "{out}");
    octocode_runtime_base::contracts::validate_query("structureSearch", row.clone())
        .expect("a valid syntaxTree row");
    let tree = run(&root.0, row.clone()).expect("syntax tree");
    assert!(
        tree["nodes"][0]
            .as_str()
            .is_some_and(|node| node.contains("expression_statement 4:")),
        "{tree}"
    );
}

/// Repairable failures carry their one lead and no advice text: a rule
/// that does not compile against a file leads to its syntax tree; a
/// language no file under a directory has leads to the query in the grammar
/// the directory does hold (a repair never removes a field the run needs).
#[test]
fn repairable_failures_carry_one_lead() {
    let root = Fixture::new();
    let file = root.0.join("a.rs");
    std::fs::write(&file, "fn a() {}\n").expect("a");
    let error = run(
        &root.0,
        json!({"operation":"match","path":file,"rule":{"kind":"not_a_real_kind"}}),
    )
    .expect_err("unknown kind");
    assert_eq!(error.code, ErrorCode::InvalidPattern, "{error:?}");
    assert!(error.hints.is_empty(), "{error:?}");
    let next = error.calls.as_ref().expect("lead");
    assert_eq!(
        next["viewSyntax"]["input"]["queries"][0]["operation"], "syntaxTree",
        "{next}"
    );

    let out = run(
        &root.0,
        json!({"operation":"match","path":root.0,"parser":"python","rule":{"pattern":"print($A)"}}),
    )
    .expect("no python file");
    let repair =
        &octocode_runtime_base::test_support::checks::related_call(&out, "structureSearch", |_| {
            true
        })["input"]["queries"][0];
    assert_eq!(repair["parser"], "rust", "{out}");
    assert_eq!(repair["rule"]["pattern"], "print($A)", "{out}");
    assert_eq!(
        out["hints"],
        json_fixture(r#"["No python file under this path was parsed."]"#),
        "{out}"
    );
}
