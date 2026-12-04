use super::bounded;
use crate::response::pages::{PageFacts, SpanFacts};
use serde_json::{Value, json};

/// A source read's row reading on through its own page walk with `window`.
fn reading_on(window: Value) -> Value {
    json!({
        "content": "1\tline\n",
        "totalLines": 182,
        "pagination": window,
        "next": {"nextPage": {"kind": "continue", "tool": "localFetch", "input": {"queries": [{"path": "f"}]}}},
    })
}

/// A line window over the 60 lines a request selected states their total:
/// what is left is bounded by the request and counted.
#[test]
fn a_selection_that_reads_on_is_bounded_by_its_request() {
    let selection = SpanFacts::window("lines", 0, 15, 60).walked(true);
    assert!(bounded(&reading_on(selection.to_value())));
}

/// A whole source states its size only as `totalLines`, never as its
/// window's total; a byte window states its source's size, and an outline
/// its own: none is bounded by the request.
#[test]
fn a_whole_source_or_a_byte_window_is_not() {
    let whole = SpanFacts::window("lines", 0, 16, 182)
        .walked(true)
        .without_total();
    assert!(!bounded(&reading_on(whole.to_value())));
    let bytes = SpanFacts::window("bytes", 0, 4_000, 90_000).walked(true);
    assert!(!bounded(&reading_on(bytes.to_value())));
    // An outline of the whole file states its own line count.
    let mut outline = reading_on(
        SpanFacts::window("lines", 0, 40, 90)
            .walked(true)
            .to_value(),
    );
    outline["view"] = json!("symbols");
    assert!(!bounded(&outline));
}

/// A page that counts a list is a page of a scan, and a walk that scans on
/// reaches past what the request named, whatever its count.
#[test]
fn a_scan_is_not_bounded_by_its_request() {
    let files = json!({"files": [], "pagination": PageFacts::counted(0, 10, 40).with_unit("files").to_value()});
    assert!(!bounded(&files));
    let complete = json!({"files": [], "pagination": PageFacts::counted(0, 4, 4).to_value()});
    assert!(!bounded(&complete));
    let mut scanning = reading_on(SpanFacts::window("lines", 0, 15, 60).to_value());
    scanning["next"]["expandScan"] = json!({"kind": "branch", "tool": "localSearch", "input": {}});
    assert!(!bounded(&scanning));
}

/// One item's requested sections, each counted whole, are bounded; a section
/// whose count is a floor, or that states no count, is not.
#[test]
fn an_items_sections_counted_whole_are_bounded() {
    let item = |commits: Value| {
        json!({
            "headCommitSha": "a",
            "commits": [],
            "sectionPagination": {
                "commits": commits,
                "body": SpanFacts::window("chars", 0, 800, 800).to_value(),
            },
        })
    };
    assert!(bounded(&item(PageFacts::counted(0, 61, 61).to_value())));
    assert!(bounded(&item(PageFacts::counted(0, 30, 61).to_value())));
    let mut floor = PageFacts::counted(0, 30, 61).to_value();
    floor["countScope"] = json!("partial");
    assert!(!bounded(&item(floor)));
    assert!(!bounded(&item(PageFacts::open(0, 30, true).to_value())));
}

/// A row that states no page block states nothing of its remainder.
#[test]
fn a_row_without_page_facts_is_not_bounded() {
    assert!(!bounded(&json!({"entries": ["a", "b"]})));
    assert!(!bounded(&json!("text")));
}
