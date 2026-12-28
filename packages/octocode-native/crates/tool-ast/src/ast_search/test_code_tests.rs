//! `testCode` on structureSearch: matches and declarations on the kept side of
//! the test-code line, test paths left unread, what was left out counted.
use super::test_rows::run;
use octocode_runtime_base::test_support::Fixture;
use octocode_test_support::json_fixture;
use serde_json::{Value, json};

/// Rust by path, mount, `#![cfg(test)]` and an inline `#[cfg(test)]`
/// module beside production code; TypeScript and Python by file name.
fn mixed() -> Fixture {
    let root = Fixture::new();
    root.write(
        "src/lib.rs",
        "#[cfg(test)]\nmod helpers;\npub fn run() { a.unwrap(); }\n#[cfg(test)]\nmod tests {\n    fn t() { b.unwrap(); }\n}\n",
    );
    root.write("src/helpers.rs", "pub fn h() { c.unwrap(); }\n");
    root.write("src/gated.rs", "#![cfg(test)]\nfn g() { d.unwrap(); }\n");
    root.write("tests/it.rs", "fn it() { e.unwrap(); }\n");
    // Not parsed by a Rust match, so never counted as left out.
    root.write("tests/README.md", "e.unwrap()\n");
    root
}

/// `path:line` of every match row, sorted, by file name.
fn hits(out: &Value) -> Vec<String> {
    let mut hits = out["files"]
        .as_array()
        .into_iter()
        .flatten()
        .flat_map(|file| {
            let path = file["path"].as_str().expect("path");
            let name = path.rsplit('/').next().unwrap_or(path).to_owned();
            file["matches"]
                .as_array()
                .into_iter()
                .flatten()
                .map(move |row| format!("{name}:{}", row["line"]))
        })
        .collect::<Vec<_>>();
    hits.sort();
    hits
}

fn unwraps(root: &Fixture, path: &std::path::Path, test_code: &str) -> Value {
    run(
        &root.0,
        json!({"operation":"match","path":path,"rule":{"pattern":"$E.unwrap()"},"testCode":test_code}),
    )
    .expect("match")
}

#[test]
fn match_keeps_its_side_of_the_test_code_line() {
    let root = mixed();
    let exclude = unwraps(&root, &root.0, "exclude");
    assert_eq!(hits(&exclude), ["lib.rs:3"], "{exclude}");
    assert_eq!(
        exclude["testCodeExcluded"],
        json_fixture(r#"{"files": 3, "lines": 1}"#),
        "{exclude}"
    );
    let only = unwraps(&root, &root.0, "only");
    assert_eq!(
        hits(&only),
        ["gated.rs:2", "helpers.rs:1", "it.rs:1", "lib.rs:6"],
        "{only}"
    );
    assert_eq!(
        only["testCodeExcluded"],
        json_fixture(r#"{"lines": 1}"#),
        "{only}"
    );
    let all = unwraps(&root, &root.0, "include");
    assert_eq!(hits(&all).len(), 5, "{all}");
    assert!(all.get("testCodeExcluded").is_none(), "{all}");
}

#[test]
fn a_single_file_match_keeps_its_side() {
    let root = mixed();
    let lib = root.0.join("src/lib.rs");
    let exclude = unwraps(&root, &lib, "exclude");
    assert_eq!(hits(&exclude), ["lib.rs:3"], "{exclude}");
    assert_eq!(
        exclude["testCodeExcluded"],
        json_fixture(r#"{"lines": 1}"#),
        "{exclude}"
    );
}

#[test]
fn inline_match_keeps_its_test_code_scope_like_a_file() {
    let root = Fixture::new();
    let content = "#[cfg(test)]\nfn tests() {}\nfn production() {}\n";
    root.write("src/lib.rs", content);
    for (scope, expected) in [("only", "tests"), ("exclude", "production")] {
        let row = json!({"operation":"match","parser":"rust","rule":{"kind":"function_item"},"testCode":scope});
        let mut file = row.clone();
        file["path"] = json!(root.0.join("src/lib.rs"));
        let mut inline = row;
        inline["content"] = json!(content);
        let file = run(&root.0, file).expect("file");
        let inline = run(&root.0, inline).expect("snippet");
        let matches = &inline["files"][0]["matches"];
        assert_eq!(matches, &file["files"][0]["matches"], "{scope}");
        assert_eq!(inline["matchCount"], 1, "{inline}");
        assert!(
            matches[0]["value"]
                .as_str()
                .expect("function")
                .contains(expected)
        );
        assert_eq!(inline["testCodeExcluded"], file["testCodeExcluded"]);
    }
}

/// Declaration names an outline lists, sorted.
fn declared(out: &Value) -> Vec<String> {
    let mut names = out["files"]
        .as_array()
        .into_iter()
        .flatten()
        .flat_map(|file| file["symbols"].as_array().into_iter().flatten())
        .filter_map(|symbol| symbol["symbolName"].as_str().map(str::to_owned))
        .collect::<Vec<_>>();
    names.sort();
    names
}

#[test]
fn symbols_keep_their_side_of_the_test_code_line() {
    let root = mixed();
    root.write("web/a.ts", "export function serve() {}\n");
    root.write("web/a.test.ts", "export function check() {}\n");
    root.write("py/test_api.py", "def test_serve():\n    pass\n");
    let outline = |test_code: &str| {
        run(
            &root.0,
            json!({"operation":"symbols","path":root.0,"testCode":test_code}),
        )
        .expect("symbols")
    };
    let exclude = outline("exclude");
    let names = declared(&exclude);
    for production in ["run", "serve"] {
        assert!(
            names.iter().any(|name| name == production),
            "{production}: {exclude}"
        );
    }
    for test in ["t", "h", "g", "it", "check", "test_serve", "tests"] {
        assert!(
            !names.iter().any(|name| name == test),
            "{test} listed: {exclude}"
        );
    }
    assert!(
        exclude["testCodeExcluded"]["files"].as_u64() >= Some(3),
        "{exclude}"
    );
    let only = outline("only");
    let names = declared(&only);
    for test in ["h", "g", "it", "check", "test_serve"] {
        assert!(names.iter().any(|name| name == test), "{test}: {only}");
    }
    for production in ["run", "serve"] {
        assert!(
            !names.iter().any(|name| name == production),
            "{production} listed: {only}"
        );
    }
}

/// A file only a `#[path]` mounts under test is read like any other, then left
/// out by its sites: its matches and its declarations stay on their side.
#[test]
fn a_path_mounted_file_is_left_out_by_its_sites() {
    let root = Fixture::new();
    root.write("src/lib.rs", "pub fn run() { a.unwrap(); }\n");
    root.write(
        "src/fixtures.rs",
        "#[cfg(test)]\n#[path = \"target_x.rs\"]\nmod target;\n",
    );
    root.write("src/target_x.rs", "pub fn gated() { b.unwrap(); }\n");
    let exclude = unwraps(&root, &root.0, "exclude");
    assert_eq!(hits(&exclude), ["lib.rs:1"], "{exclude}");
    assert_eq!(exclude["testCodeExcluded"]["files"], 1, "{exclude}");
    let only = unwraps(&root, &root.0, "only");
    assert_eq!(hits(&only), ["target_x.rs:1"], "{only}");
    let symbols = run(
        &root.0,
        json!({"operation":"symbols","path":root.0.join("src"),"testCode":"exclude"}),
    )
    .expect("symbols");
    assert!(
        !symbols.to_string().contains("gated"),
        "left out by its declarations: {symbols}"
    );
}

/// A match whose verdict needed a parent no read can admit is unproven, and the
/// row says so instead of counting the module as production.
#[test]
fn a_parent_that_cannot_be_read_leaves_the_match_partial() {
    let root = Fixture::new();
    let parent = root.write("src/lib.rs", "pub mod sub;\n");
    let module = root.write("src/sub.rs", "pub fn f() { a.unwrap(); }\n");
    let over = u64::try_from(octocode_engine::memory::MEMORY.limit()).expect("limit") + 1;
    std::fs::File::options()
        .write(true)
        .open(parent)
        .and_then(|file| file.set_len(over))
        .expect("sparse parent");
    for path in [root.0.as_path(), module.as_path()] {
        let out = unwraps(&root, path, "exclude");
        assert_eq!(out["isPartial"], true, "{out}");
        assert!(out.to_string().contains("testCode verdict"), "{out}");
    }
}

/// A directory outline under `testCode` whose verdict needed a parent no read can
/// admit counts the file as production only with a note: the verdict is unproven,
/// on the page and with the file it could not read, in either scope.
#[test]
fn an_outline_whose_verdict_needed_an_unreadable_parent_says_so() {
    let root = Fixture::new();
    root.write("src/module/inner.rs", "pub fn inner() {}\n");
    let parent = root.write("src/module.rs", "#[cfg(test)]\nmod inner;\n");
    let over = u64::try_from(octocode_engine::memory::MEMORY.limit()).expect("limit") + 1;
    std::fs::OpenOptions::new()
        .write(true)
        .open(&parent)
        .and_then(|file| file.set_len(over))
        .expect("sparse parent");
    for scope in ["exclude", "only"] {
        let out = run(
            &root.0,
            json!({"operation":"symbols","path":root.0.join("src/module"),"testCode":scope}),
        )
        .expect("outline");
        assert_eq!(out["isPartial"], true, "{scope}: {out}");
        assert!(
            out.to_string().contains("testCode verdict"),
            "{scope}: {out}"
        );
        assert!(
            out["partialReasons"]
                .to_string()
                .contains("filesUnevaluated"),
            "{scope}: {out}"
        );
    }
}

/// An empty answer speaks only of the grammars its scope searched: a test-side
/// file a `testCode` scope leaves out unread names no grammar in the pattern's
/// shape notes, the inferred language or the skipped grammars, whatever it is.
#[test]
fn an_empty_answer_names_only_the_grammars_its_scope_read() {
    let root = Fixture::new();
    // Each source file spells the pattern's literal, so each is parsed and
    // the pattern's shape is compared with its nodes.
    root.write("src/lib.rs", "// missing\npub fn run() {}\n");
    root.write("tests/fixtures/a.py", "# missing\nrun()\n");
    root.write(
        "tests/fixtures/b.go",
        "package b\n\n// missing\nfunc f() { run() }\n",
    );
    root.write("tests/fixtures/c.css", "a { color: red; }\n");
    let empty = |test_code: &str| {
        run(
            &root.0,
            json!({"operation":"match","path":root.0,"rule":{"pattern":"missing($X)"},"testCode":test_code}),
        )
        .expect("match")
    };
    let shapes = |out: &Value| {
        out["diagnostics"]
            .as_array()
            .into_iter()
            .flatten()
            .filter(|note| note["code"] == "structural.pattern.shape")
            .count()
    };
    // Every grammar searched: each shape is said, beside the css no grammar reads.
    let all = empty("include");
    assert!(shapes(&all) > 1, "{all}");
    assert!(all["skippedFormats"].is_object(), "{all}");
    // Only the Rust file is read: one shape, one grammar, nothing skipped.
    let production = empty("exclude");
    assert_eq!(production["status"], "empty", "{production}");
    assert_eq!(shapes(&production), 1, "{production}");
    assert_eq!(production["inferredLanguage"], "rust", "{production}");
    assert!(production.get("skippedGrammars").is_none(), "{production}");
    assert!(production.get("skippedFormats").is_none(), "{production}");
    assert!(
        !production.to_string().contains("c.css"),
        "a test-side file is no unparsed gap: {production}"
    );
}
