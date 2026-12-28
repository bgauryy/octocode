use super::super::select::{AUTO_MIN_LINES, AUTO_MIN_SAVINGS};
use super::*;

fn auto(source: &str, mut fields: serde_json::Value) -> LocalFetchResult {
    fields["view"] = json!("auto");
    let result = fetch_window(source, &query(fields), 50_000);
    assert!(result.error.is_none(), "{result:?}");
    assert!(result.view_fallback.is_none(), "{result:?}");
    assert!(
        !result.content.as_deref().unwrap_or_default().is_empty(),
        "{result:?}"
    );
    result
}

#[test]
fn selection_must_pay_for_its_marker_and_reach_the_line_floor() {
    for (lines, savings, expected) in [
        (AUTO_MIN_LINES - 1, AUTO_MIN_SAVINGS * 2, None),
        (AUTO_MIN_LINES, AUTO_MIN_SAVINGS - 1, None),
        (AUTO_MIN_LINES, AUTO_MIN_SAVINGS, None),
        (
            AUTO_MIN_LINES,
            AUTO_MIN_SAVINGS + 1,
            Some(ReadView::Compact),
        ),
    ] {
        let source = " ".repeat(savings) + &"call();\n".repeat(lines);
        let result = auto(&source, json!({}));
        assert_eq!(result.view, expected, "{result:?}");
        if expected.is_none() {
            assert_eq!(result.content.as_deref(), Some(source.as_str()));
        }
    }
}

#[test]
fn gaps_neither_count_as_lines_nor_make_a_comment_only_view_nonempty() {
    let ranges = json!({"ranges":[{"startLine":1,"endLine":2},{"startLine":5,"endLine":6}]});
    let code = "call(); // a very long explanation\n".repeat(8);
    assert!(auto(&code, ranges).view.is_none());
    let comments = "// a very long explanation\n".repeat(8);
    for selection in [
        json!({}),
        json!({"ranges":[{"startLine":1,"endLine":3},{"startLine":5,"endLine":8}]}),
    ] {
        let result = auto(&comments, selection);
        assert!(result.view.is_none());
        assert!(result.content.expect("content").contains("explanation"));
    }
}

#[test]
fn missing_grammars_and_as_is_formats_remain_exact() {
    let source = "     untouched text       \n".repeat(AUTO_MIN_LINES);
    for path in ["input.unknown", "notes.md", "config.yaml"] {
        let result = auto(&source, json!({"path":path}));
        assert_eq!(result.content.as_deref(), Some(source.as_str()), "{path}");
        assert!(result.view.is_none());
    }
}

#[test]
fn the_expanded_block_qualifies_only_when_its_hits_survive() {
    let source = "function run() {\n        // preserve this selected explanation\n        start();\n        stop();\n}\n";
    // Auto keeps every comment, so a hit inside one survives the view.
    let hit = auto(source, json!({"matchString":["explanation"], "block":true}));
    assert_eq!(hit.view, Some(ReadView::Compact), "{hit:?}");
    assert!(hit.content.expect("comment").contains("explanation"));
    for selection in [
        json!({"matchString":["start"],"block":true}),
        json!({"ranges":[{"startLine":3,"endLine":3}],"block":true}),
    ] {
        let result = auto(source, selection);
        assert_eq!(result.view, Some(ReadView::Compact), "{result:?}");
        assert!(result.content.expect("block").contains("function run"));
    }
}

#[test]
fn continuation_resolves_once_before_the_first_short_page() {
    for (source, expected) in [
        (
            "        call();        // long enough to cover the marker\n".repeat(21),
            "auto",
        ),
        ("// comment only\n".repeat(21), "content"),
    ] {
        let q = query(json!({"view":"auto","limit":2}));
        let first = fetch_window(&source, &q, 5000);
        let next = first.next.unwrap().continue_window.unwrap().query;
        assert_eq!(serde_json::to_value(&next).unwrap()["view"], expected);
        let (actual, pages) = walk(&source, q, 5000);
        assert!(pages > 1);
        let explicit = query(json!({"view":expected}));
        assert_eq!(actual, walk(&source, explicit, 50_000).0);
    }
}

#[test]
fn interior_blank_rows_are_already_omitted_from_numbered_content() {
    for ending in ["\n", "\r\n"] {
        let source = format!("x();{}y();{ending}", ending.repeat(AUTO_MIN_SAVINGS));
        assert!(auto(&source, json!({})).view.is_none());
    }
}

#[test]
fn a_rescan_cannot_lose_a_hit_anchored_to_the_original_eof() {
    let source = "    a(); // long comment\n".repeat(AUTO_MIN_LINES) + "x(); // needle";
    let result = auto(
        &source,
        json!({
            "matchString":[r"needle\z"], "regexEngine":"rust",
            "contextLines":{"before":AUTO_MIN_LINES,"after":0}
        }),
    );
    assert!(result.view.is_none());
    assert!(result.content.expect("hit").contains("needle"));
}

#[test]
fn blank_padding_does_not_qualify_an_excerpt() {
    let source = "\n \n\t\n// essential explanation of this single call\nstart();\n";
    for scope in [json!({}), json!({"ranges":[{"startLine":1,"endLine":5}]})] {
        assert!(auto(source, scope).view.is_none());
    }
}

#[test]
fn each_returned_page_pays_for_its_own_marker() {
    let source = " ".repeat(AUTO_MIN_SAVINGS + 1) + &"call();\n".repeat(AUTO_MIN_LINES);
    assert!(auto(&source, json!({})).view.is_some());
    assert!(auto(&source, json!({"limit":1})).view.is_none());
    let many = source + &"call();\n".repeat(400);
    assert!(
        fetch_window(&many, &query(json!({"view":"auto"})), 1200)
            .view
            .is_none()
    );
}

#[test]
fn dense_compact_only_languages_skip_transformation() {
    let text = format!(
        "/*! preserved license */\n\n\n\n\n{}",
        ".x{color:red}".repeat(1000)
    );
    for path in ["app.css", "app.scss"] {
        assert!(
            super::super::select::minified(&text, path).is_some(),
            "{path}"
        );
    }
}

#[test]
fn supported_directives_and_docs_survive_auto() {
    for (path, source, required) in [
        (
            "app.py",
            "import        sys  # noqa\nx        =        1\ny        =        2\nz        =        3\n# ordinary prose worth keeping\n",
            "# noqa",
        ),
        (
            "app.rs",
            "/// # Safety\n///\n/// Requires a valid pointer.\npub unsafe fn run() {\n            call();      // ordinary prose worth keeping\n}\n",
            "/// # Safety\n2:///\n3:/// Requires",
        ),
        (
            "app.ts",
            "/** Important API contract. */\nfunction f() {\n            start();     // ordinary prose worth keeping\n            stop();\n}\n",
            "/** Important API contract. */",
        ),
    ] {
        let row = auto(source, json!({"path":path}));
        assert_eq!(row.view, Some(ReadView::Compact), "{row:?}");
        assert!(
            row.content.as_deref().unwrap().contains(required),
            "{row:?}"
        );
    }
}

#[test]
fn compact_without_grammar_keeps_literal_whitespace() {
    for (path, source) in [
        ("script.sql", "SELECT $$hello  \n\n  there  \n$$;\n"),
        ("script.sh", "cat <<'TXT'\nhello  \n\n  there  \nTXT\n"),
    ] {
        let row = fetch_window(source, &query(json!({"path":path,"view":"compact"})), 5000);
        assert_eq!(row.content.as_deref(), Some(source), "{row:?}");
        assert!(row.view.is_none());
    }
}

#[test]
fn sparse_compact_pages_return_every_hit_after_each_gap() {
    let source: String = (1..=96)
        .map(|n| {
            let name = if n % 3 == 0 { "skip" } else { "keep" };
            format!("    const {name}_{n}    =    {n}; // explanatory text to remove\r\n")
        })
        .collect();
    let expected: Vec<_> = source
        .lines()
        .zip(1u64..)
        .filter_map(|(line, at)| line.contains("keep_").then_some(at))
        .collect();
    for view in ["auto", "compact"] {
        let q = query(json!({"view":view,"matchString":["keep_", "keep_1"],"limit":7}));
        let (text, pages) = walk(&source, q, 2000);
        assert!(pages > 1);
        let actual: Vec<_> = text
            .lines()
            .filter(|line| line.contains("const keep_"))
            .filter_map(octocode_runtime_base::response::numbered::plain_line)
            .collect();
        assert_eq!(actual, expected, "{view}");
    }
}

#[test]
fn auto_keeps_every_comment_and_compact_drops_the_plain_ones() {
    let source = "function  run() {\n    // plain overload note\n    start();   // trailing remark\n    /* block\n       remark */\n    stop();\n    done();\n}\n";
    let auto_row = auto(source, json!({}));
    assert_eq!(auto_row.view, Some(ReadView::Compact), "{auto_row:?}");
    let shown = auto_row.content.expect("auto content");
    for kept in ["// plain overload note", "// trailing remark", "remark */"] {
        assert!(shown.contains(kept), "auto lost {kept}: {shown}");
    }
    let compact = fetch_window(source, &query(json!({"view":"compact"})), 50_000);
    let shown = compact.content.expect("compact content");
    assert!(
        !shown.contains("remark") && !shown.contains("overload"),
        "{shown}"
    );
}

#[test]
fn json_auto_and_compact_drop_indentation_but_never_join_lines() {
    let source = "{\n    \"a\": 1,\n    \"b\": [\n        1,\n        2\n    ],\n    \"s\": \"  // keep   \"\n}\n";
    for view in ["auto", "compact"] {
        let row = fetch_window(
            source,
            &query(json!({"path":"data.json","view":view})),
            50_000,
        );
        assert_eq!(row.view, Some(ReadView::Compact), "{view}: {row:?}");
        let shown = row.content.expect("content");
        assert_eq!(shown.lines().count(), source.lines().count(), "{view}");
        assert!(shown.contains("\"  // keep   \""), "{view}");
        assert!(!shown.contains("    \"a\""), "{view}: {shown}");
    }
}
