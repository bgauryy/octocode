//! `extensions` on `symbols`: the filter a `files` listing runs, beside
//! `include`, `testCode` and `parserGlobs`.

use super::*;
use serde_json::Value;

/// A tree whose every file declares `go`, in three grammars and two names no
/// extractor reads.
fn mixed() -> Fixture {
    let root = Fixture::new();
    root.write("src/a.py", "def go():\n    pass\n");
    root.write("src/api/b.py", "def go():\n    pass\n");
    root.write("tests/test_c.py", "def go():\n    pass\n");
    root.write("src/d.ts", "export function go() {}\n");
    root.write("docs/f.md", "# go\n");
    root.write("src/g.foo", "def go():\n    pass\n");
    root
}

/// The names of the files a page outlines, in order.
fn names(out: &Value) -> Vec<String> {
    out["files"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|file| file["path"].as_str())
        .map(|path| octocode_tools_shared::display_name(std::path::Path::new(path)))
        .collect()
}

#[test]
fn symbols_outline_only_the_files_of_their_extensions() {
    let root = mixed();
    for (extra, kept) in [
        (
            json!({"extensions": ["py"]}),
            vec!["a.py", "b.py", "test_c.py"],
        ),
        (json!({"extensions": ["ts"]}), vec!["d.ts"]),
        (
            json!({"extensions": ["py"], "include": ["**/api/**"]}),
            vec!["b.py"],
        ),
        (
            json!({"extensions": ["py"], "testCode": "exclude"}),
            vec!["a.py", "b.py"],
        ),
        (
            json!({"extensions": ["foo"], "parserGlobs": {"python": ["*.foo"]}}),
            vec!["g.foo"],
        ),
        (
            json!({"extensions": ["ts"], "parserGlobs": {"python": ["*.foo"]}}),
            vec!["d.ts"],
        ),
    ] {
        let out = empty_outline(&root.0, extra.clone());
        assert_eq!(names(&out), kept, "{extra}: {out}");
        assert_eq!(out["filesScanned"], json!(kept.len()), "{extra}: {out}");
        assert_eq!(out["diagnostics"], json!([]), "{extra}: {out}");
    }
}

/// An extension no extractor reads is named, beside declarations too.
#[test]
fn an_extension_without_an_extractor_is_named() {
    let root = mixed();
    for (extensions, kept) in [
        (json!(["md"]), Vec::<&str>::new()),
        (json!(["md", "ts"]), vec!["d.ts"]),
    ] {
        let out = empty_outline(&root.0, json!({"extensions": extensions}));
        assert_eq!(names(&out), kept, "{out}");
        assert_eq!(
            out["diagnostics"][0]["code"], "structural.language.unsupported",
            "{out}"
        );
        let message = out["diagnostics"][0]["message"].as_str().expect("message");
        assert!(
            message.contains(".md") && !message.contains(".ts"),
            "{message}"
        );
    }
}

/// No file of the extension, a directory's or the one named: nothing was
/// outlined, and the lead drops the filter.
#[test]
fn an_extension_no_file_has_outlines_nothing_and_leads_past_itself() {
    let root = mixed();
    for extra in [
        json!({"extensions": ["go"]}),
        json!({"extensions": ["py"], "path": root.0.join("src/d.ts")}),
    ] {
        let out = empty_outline(&root.0, extra.clone());
        assert_eq!(out["status"], "empty", "{extra}: {out}");
        let hint = out["hints"][0].as_str().expect("hint");
        assert!(
            hint.starts_with("Nothing searched") && hint.contains("extensions"),
            "{extra}: {hint}"
        );
        let broader = &out["related"][0]["input"]["queries"][0];
        assert_eq!(broader["operation"], "symbols", "{extra}: {out}");
        assert!(broader["extensions"].is_null(), "{extra}: {broader}");
    }
}

/// Later pages keep the filter, and another filter's page is refused.
#[test]
fn every_outline_page_keeps_the_extensions_it_started_with() {
    let root = mixed();
    let first = empty_outline(&root.0, json!({"extensions": ["py"], "limit": 1}));
    let next = first["next"]["nextPage"]["input"]["queries"][0].clone();
    assert_eq!(next["extensions"], json!(["py"]), "{first}");
    let rest = empty_outline(&root.0, next.clone());
    assert_eq!(names(&rest), ["b.py", "test_c.py"], "{rest}");
    let mut other = next;
    other["extensions"] = json!(["py", "ts"]);
    let moved = empty_outline(&root.0, other);
    assert_eq!(moved["errorCode"], "staleSnapshot", "{moved}");
}
