//! Selection, fallback and parse budget checks for compact and symbols reads.
use super::super::*;
use octocode_contract_types::{ErrorCode, LocalFetchQuery};
use octocode_runtime_base::execution::cancel::NeverCancel;
use octocode_runtime_base::security::ContentSecurity;
use octocode_test_support::json_fixture;
use serde_json::json;
use std::path::Path;

#[test]
fn a_small_selection_reserves_space_for_its_own_output() {
    let prefix = "const a = 1;\n".repeat(1024);
    let selected = "  // gone\n  call();\n";
    let source = format!("{prefix}{selected}");
    let first = prefix.lines().count() + 1;
    let view = super::rendered(
        &source,
        selected,
        "m.js",
        Some(&[first, first + 1]),
        true,
        octocode_syntax::minify::apply::Comments::Drop,
        &NeverCancel,
    )
    .expect("within parse budget");
    assert_eq!(view.lines_of(&[first, first + 1]), "\ncall();\n");
    assert!(view.text.capacity() < prefix.len());
}

#[test]
fn omitted_windows_survive_even_when_their_comments_disappear() {
    let source = "// first\nskipped();\nkeep();\nskipped();\n// last\n";
    let lines = [1, super::OMISSION_LINE, 3, super::OMISSION_LINE, 5];
    let view = super::rendered(
        source,
        "// first\n--\nkeep();\n--\n// last\n",
        "m.js",
        Some(&lines),
        false,
        octocode_syntax::minify::apply::Comments::Drop,
        &NeverCancel,
    )
    .expect("within parse budget");
    let mut expected = String::from(super::GAP);
    super::push_numbered(&mut expected, 3, "keep();\n");
    expected.push_str(super::GAP);
    assert_eq!(view.text, expected);
    assert!(view.rows.is_empty(), "no match index for a range read");
}

/// A script just past the parse budget, one short call per line (minified
/// text is refused before any parse estimate: see
/// `minified_text_gets_neither_view`), and the path it is read at.
fn dense() -> (String, &'static str) {
    let budget = octocode_syntax::structural::parse_budget();
    let calls = budget / octocode_syntax::structural::BYTES_PER_TOKEN / 5 + 1000;
    (
        format!("var a=[{}eval(zzz)];\n", "f(1),\n".repeat(calls)),
        "/fixture/dense.js",
    )
}

fn served(source: &str, path: &str, view: &str) -> serde_json::Value {
    let query: LocalFetchQuery =
        serde_json::from_value(json!({"path": path, "view": view})).expect("query");
    let row = process_fetched_content(
        &query,
        source.as_bytes(),
        Path::new(path),
        &SourceFacts::default(),
        &ContentSecurity::new(),
        &NeverCancel,
    );
    serde_json::to_value(&row).expect("serialize")
}

#[test]
fn a_compact_read_too_large_to_lex_serves_the_exact_text_unflagged() {
    let (source, path) = dense();
    let row = served(&source, path, "compact");
    for flag in ["viewFallback", "minified", "view"] {
        assert!(row.get(flag).is_none(), "{flag}: {:.600}", row.to_string());
    }
    assert_eq!(
        row["content"],
        served(&source, path, "content")["content"],
        "the content view's page is served"
    );
}

/// L6: a symbols read of a source too large to parse falls back as the
/// compact read of it does: the content view's page, with the view served
/// and the reason in `viewFallback`.
#[test]
fn a_symbols_read_too_large_to_parse_serves_the_content_view_and_says_why() {
    let (source, path) = dense();
    let row = served(&source, path, "symbols");
    assert_eq!(
        row["viewFallback"],
        json_fixture(
            r#"{
                "requested": "symbols",
                "applied": "content",
                "reason": "too-large"
            }"#
        ),
        "{:.600}",
        row.to_string()
    );
    assert_eq!(
        row["content"],
        served(&source, path, "content")["content"],
        "the content view's page is served"
    );
}

/// A plain source within the budget is still compacted and outlined.
#[test]
fn a_source_within_the_budget_is_still_compacted_and_outlined() {
    let source = "// note\nfunction run() {\n  return 1;\n}\n".repeat(40);
    let row = served(&source, "/fixture/plain.js", "compact");
    assert_eq!(row["minified"], json!(true), "{:.600}", row.to_string());
    let row = served(&source, "/fixture/plain.js", "symbols");
    assert_eq!(row["view"], json!("symbols"), "{:.600}", row.to_string());
}

/// Minified text gets neither a compact view nor an outline, and is not
/// parsed for one. A compact read is its exact text, stating no
/// `minified`; a symbols read is a short notice that routes to matchString, which
/// still serves each match with its window. A source with one long line
/// among many short ones is still outlined.
#[test]
fn minified_text_gets_neither_view() {
    let bundle = format!(
        "!function(){{{}}}();\n",
        (0..4_000)
            .map(|at| format!("var a{at}=b{at}(c,d);"))
            .collect::<String>()
    );
    let path = "/fixture/bundle.min.js";
    let row = served(&bundle, path, "compact");
    for flag in ["viewFallback", "minified", "view"] {
        assert!(row.get(flag).is_none(), "{flag}: {:.600}", row.to_string());
    }
    assert!(row.get("errorCode").is_none(), "{:.600}", row.to_string());
    assert!(
        row["content"]
            .as_str()
            .is_some_and(|content| content.contains("var a0=b0(c,d);")),
        "{:.600}",
        row.to_string()
    );
    let row = served(&bundle, path, "symbols");
    assert_eq!(
        row["errorCode"],
        json!(ErrorCode::LargeSourceWindowOnly),
        "{:.600}",
        row.to_string()
    );
    let error = row["error"].as_str().expect("error");
    assert!(
        error.contains("Minified") && error.contains("matchString"),
        "{error}"
    );
    assert!(row.get("content").is_none(), "{:.300}", row.to_string());
    assert!(row.to_string().len() < 1_000, "{}", row.to_string().len());
    let query: LocalFetchQuery =
        serde_json::from_value(json!({"path": path, "matchString": ["a3999=b3999"]}))
            .expect("query");
    let row = serde_json::to_value(process_fetched_content(
        &query,
        bundle.as_bytes(),
        Path::new(path),
        &SourceFacts::default(),
        &ContentSecurity::new(),
        &NeverCancel,
    ))
    .expect("serialize");
    assert!(
        row["content"]
            .as_str()
            .is_some_and(|content| content.contains("a3999=b3999")),
        "{:.600}",
        row.to_string()
    );
    let mut code = "function run() {\n  return 1;\n}\n".repeat(400);
    code.push_str(&format!("const blob = \"{}\";\n", "x".repeat(20_000)));
    let row = served(&code, "/fixture/one_long_line.js", "symbols");
    assert_eq!(row["view"], "symbols", "{:.600}", row.to_string());
}

/// What the tight-line branch of `select::minified` reads of `text`: its
/// bytes per line, and its spaces and tabs in hundredths of a percent of
/// its bytes other than newlines (`400` is 4%).
fn tightness(text: &str) -> (usize, usize) {
    let blanks = text
        .bytes()
        .filter(|byte| matches!(byte, b' ' | b'\t'))
        .count();
    let newlines = text.bytes().filter(|byte| *byte == b'\n').count();
    (
        text.len() / newlines,
        blanks * 100 * 100 / (text.len() - newlines),
    )
}

/// A minified bundle under a short license banner, shaped as
/// `lodash.min.js`: the banner's short lines pull the average under
/// `MINIFIED_LINE_BYTES`, while spaces stay a few hundredths of its bytes.
/// It gets neither view, as `minified_text_gets_neither_view`'s bundle.
#[test]
fn a_bundle_under_a_banner_is_minified_text() {
    use super::super::select::{
        MINIFIED_LINE_BYTES, MINIFIED_TIGHT_BLANK_PERCENT, MINIFIED_TIGHT_LINE_BYTES,
    };
    let mut bundle = String::from(
        "/**\n * @license\n * Lodash <https://lodash.com/>\n * Copyright OpenJS Foundation and other contributors <https://openjsf.org/>\n * Released under MIT license <https://lodash.com/license>\n */\n",
    );
    for line in 0..140 {
        let mut row = String::new();
        for at in 0.. {
            if row.len() >= 500 {
                break;
            }
            row.push_str(&format!(
                "function n{line}_{at}(n,t,r){{var e=-1,u=null==n?0:n.length;for(;++e<u;)t=r(t,n[e],e,n);return t}}"
            ));
        }
        bundle.push_str(&row);
        bundle.push('\n');
    }
    let (average, blank_hundredths) = tightness(&bundle);
    assert!(
        (MINIFIED_TIGHT_LINE_BYTES..MINIFIED_LINE_BYTES).contains(&average)
            && blank_hundredths <= MINIFIED_TIGHT_BLANK_PERCENT * 100,
        "{average} B/line, {blank_hundredths} hundredths of a percent blank"
    );
    let path = "/fixture/lodash.min.js";
    let row = served(&bundle, path, "compact");
    for flag in ["viewFallback", "minified", "view"] {
        assert!(row.get(flag).is_none(), "{flag}: {:.600}", row.to_string());
    }
    assert_eq!(
        row["content"],
        served(&bundle, path, "content")["content"],
        "the exact text is served"
    );
    let row = served(&bundle, path, "symbols");
    assert_eq!(
        row["errorCode"],
        json!(ErrorCode::LargeSourceWindowOnly),
        "{:.600}",
        row.to_string()
    );
    assert!(row.get("content").is_none(), "{:.300}", row.to_string());
}

/// Hand-written code whose long lines hold a few more spaces than a
/// minifier leaves is not minified: it is outlined.
#[test]
fn long_hand_written_lines_with_spaces_are_not_minified_text() {
    use super::super::select::{
        MINIFIED_LINE_BYTES, MINIFIED_TIGHT_BLANK_PERCENT, MINIFIED_TIGHT_LINE_BYTES,
    };
    let code: String = (0..40)
        .map(|at| {
            let clauses: String = (0..14)
                .map(|k| {
                    let and = if k % 3 == 0 { "&&" } else { " && " };
                    format!("{and}validate(input.value{k}, options.limit{k})")
                })
                .collect();
            format!("export function check{at}(input, options) {{\n  return true{clauses};\n}}\n")
        })
        .collect();
    let (average, blank_hundredths) = tightness(&code);
    assert!(
        (MINIFIED_TIGHT_LINE_BYTES..MINIFIED_LINE_BYTES).contains(&average)
            && (MINIFIED_TIGHT_BLANK_PERCENT * 100..MINIFIED_TIGHT_BLANK_PERCENT * 200)
                .contains(&blank_hundredths),
        "{average} B/line, {blank_hundredths} hundredths of a percent blank"
    );
    let row = served(&code, "/fixture/checks.js", "symbols");
    assert_eq!(row["view"], "symbols", "{:.600}", row.to_string());
}
