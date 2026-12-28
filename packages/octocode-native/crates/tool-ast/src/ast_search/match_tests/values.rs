//! Complete selected match values and intentional structural expansions.

use super::*;

/// A captured value is never capped for display: on a line a row holds it
/// is stated whole; on a line too long for a row (a localFetch read pages it
/// in bytes) the row shows its head, the capture states its span, and the
/// page's required read delivers the line, as a lean row's would.
#[test]
fn captured_values_stay_whole_or_are_read_whole() {
    use octocode_tools_shared::source_view::pagination::MIN_BYTE_PAGE;
    for size in [40, 600, 50_000] {
        let root = Fixture::new();
        let literal = format!("\"{}END_OF_VALUE\"", "é😀界".repeat(size));
        let selected = format!("call({literal})");
        let line = format!("fn main() {{ {selected}; }}");
        root.write("long.rs", format!("{line}\n"));
        let out = run(
            &root.0,
            json!({"operation":"match","path":root.0.join("long.rs"),
            "rule":{"pattern":"call($A)"},"includeCaptures":true}),
        )
        .expect("complete value");
        let row = &out["files"][0]["matches"][0];
        assert!(row.get("clipped").is_none());
        assert!(
            out["next"]
                .as_object()
                .is_none_or(|next| next.keys().all(|name| !name.starts_with("expandValues"))),
            "complete values need no size-driven expansion"
        );
        let capture = &row["metavarRanges"]["A"][0];
        let reads = out["related"]
            .as_array()
            .into_iter()
            .flatten()
            .filter(|call| call["tool"] == "localFetch")
            .collect::<Vec<_>>();
        if line.len() <= MIN_BYTE_PAGE {
            assert_eq!(row["value"], selected, "size {size}: {out}");
            assert_eq!(capture["text"], literal, "size {size}");
            assert!(reads.is_empty(), "size {size}: {out}");
            continue;
        }
        let head = row["value"]
            .as_str()
            .and_then(|value| value.strip_suffix(" …"))
            .expect("a head");
        assert!(selected.starts_with(head), "size {size}: {head}");
        assert!(capture.get("text").is_none(), "size {size}: {capture}");
        // Its span, in UTF-16 units from 1, cuts exactly its text out of the
        // line (the runtime's
        // `what_a_windowed_row_captures_is_cut_from_the_line_its_read_rebuilds`
        // cuts it out of the line the read delivers).
        assert_eq!(
            (&capture["line"], &capture["endLine"]),
            (&json!(1), &json!(1))
        );
        let at = |key: &str| capture[key].as_u64().expect("a column") as usize - 1;
        let units = line.encode_utf16().collect::<Vec<_>>();
        assert!(
            String::from_utf16(&units[at("column")..at("endColumn")]).expect("text") == literal,
            "size {size}: {capture}"
        );
        assert_eq!(reads.len(), 1, "size {size}: {out}");
        assert_eq!(
            reads[0]["input"]["queries"][0]["ranges"],
            json!([{"startLine": 1, "endLine": 1}]),
            "size {size}"
        );
    }
}

#[test]
fn block_expansion_reaches_the_complete_body_and_captures() {
    let root = Fixture::new();
    let body = (0..600)
        .map(|i| format!("    let v{i} = {i};\n"))
        .collect::<String>();
    let selected = format!("fn big() {{\n{body}}}");
    root.write("block.rs", format!("{selected}\n"));
    let query = json!({"operation":"match","path":root.0.join("block.rs"),
        "rule":{"pattern":"fn $N() { $$$B }"}});
    let out = run(&root.0, query.clone()).expect("lean block");
    // A complete result with a clipped row carries no call: the row says
    // it is clipped, and `includeCaptures` returns it whole.
    assert!(out.get("next").is_none(), "{out}");
    assert!(out.get("related").is_none(), "{out}");
    let lean = out["files"][0]["matches"][0]["value"]
        .as_str()
        .expect("value");
    assert!(lean.ends_with('…'), "{out}");
    let mut next = query;
    next["includeCaptures"] = json!(true);
    let next = &next;
    let full = run(&root.0, next.clone()).expect("complete body");
    assert_eq!(full["files"][0]["matches"][0]["value"], selected);
    assert_eq!(
        full["files"][0]["matches"][0]["metavarRanges"]["B"]
            .as_array()
            .expect("captures")
            .len(),
        600
    );
    assert!(only_read_left(&full), "{full}");
}

#[test]
fn complete_match_values_preserve_comments_newlines_and_indentation() {
    let root = Fixture::new();
    let selected = "call(\n    // retain this comment\n    \"value\"\n)";
    root.write("comments.rs", format!("fn main() {{ {selected}; }}\n"));
    for captures in [false, true] {
        let out = run(
            &root.0,
            json!({"operation":"match","path":root.0.join("comments.rs"),
            "rule":{"pattern":"call($$$A)"},"includeCaptures":captures}),
        )
        .expect("match");
        assert_eq!(out["files"][0]["matches"][0]["value"], selected, "{out}");
    }
}
