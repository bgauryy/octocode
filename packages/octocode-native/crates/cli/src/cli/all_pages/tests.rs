use super::join_pages;
use serde_json::json;

#[test]
fn whole_rows_from_every_page_join_once_and_the_walk_envelope_is_dropped() {
    let pages = [
        json!({"results": [{"index": 0, "data": {"a": 1}}], "next": {"tool": "localSearch", "input": {"cursor": "c2"}}, "expiresAt": "x"}),
        json!({"results": [{"index": 1, "data": {"a": 2}}]}),
    ];
    let reply = join_pages("localSearch", &pages).expect("joined");
    assert_eq!(
        reply["results"],
        json!([{"index": 0, "data": {"a": 1}}, {"index": 1, "data": {"a": 2}}])
    );
    assert_eq!(reply["pages"], 2);
    assert!(reply.get("next").is_none() && reply.get("expiresAt").is_none());
}

#[test]
fn shared_data_fills_each_row_without_overriding_its_own_fields() {
    let pages = [
        json!({"shared": {"data": {"path": "p", "kind": "k"}}, "results": [{"index": 0, "data": {"kind": "own"}}]}),
    ];
    let reply = join_pages("localSearch", &pages).expect("joined");
    assert_eq!(
        reply["results"][0]["data"],
        json!({"kind": "own", "path": "p"})
    );
}

#[test]
fn a_failed_later_page_keeps_the_rows_read_and_reports_its_error_and_next() {
    let pages = [
        json!({"results": [{"index": 0, "data": {"a": 1}}], "next": {"input": {"cursor": "c2"}}}),
        json!({"error": "expired", "errorCode": "staleSnapshot", "next": {"input": {"restart": true}}}),
    ];
    let reply = join_pages("localSearch", &pages).expect("joined");
    assert_eq!(reply["results"], json!([{"index": 0, "data": {"a": 1}}]));
    assert_eq!(reply["errorCode"], "staleSnapshot");
    assert_eq!(reply["next"], json!({"input": {"restart": true}}));
}

#[test]
fn a_row_whose_pieces_stop_before_the_last_is_an_error() {
    let pages = [
        json!({"results": [{"index": 0, "rowPart": {"part": 1, "of": 2, "text": "/data/text"}, "data": {"text": "ab"}}]}),
    ];
    assert!(join_pages("localSearch", &pages).is_err());
}

/// A walk that starts at a cursor inside a split row joins the row from the
/// piece it opened at; only the walk's first page may open a row there.
#[test]
fn a_walk_opened_inside_a_split_row_joins_it_from_there() {
    let piece = |part: u64, text: &str| json!({"index": 0, "rowPart": {"part": part, "of": 3, "text": "/data/text"}, "data": {"text": text}});
    let pages = [
        json!({"results": [piece(2, "cd")], "next": {"input": {"cursor": "c3"}}}),
        json!({"results": [piece(3, "ef")]}),
    ];
    let reply = join_pages("localFetch", &pages).expect("joined");
    let rows = reply["results"].as_array().expect("rows");
    assert_eq!(rows.len(), 1, "{reply}");
    assert_eq!(rows[0]["data"]["text"], "cdef", "{reply}");
    assert_eq!(rows[0]["rowPart"]["part"], 2, "{reply}");
    assert!(
        reply["warnings"].to_string().contains("not read"),
        "{reply}"
    );
    // A later page that opens a row inside it lost the pieces before.
    let later = [
        json!({"results": [{"index": 1, "data": {"text": "x"}}], "next": {"input": {"cursor": "c2"}}}),
        json!({"results": [piece(2, "cd")]}),
    ];
    assert!(join_pages("localFetch", &later).is_err());
}

/// A later part states required evidence its first part delivered in the
/// empty form the output schema admits (`""`, `[]`): the pager keeps it only
/// so the part validates (`PageContextFields::keep_later`). A reader keeps
/// the first part's value, as the engine's own rejoin does; any other
/// difference is still a disagreement.
#[test]
fn a_later_part_s_empty_required_string_keeps_the_first_part_s_value() {
    let piece = |part: u64, text: &str, label: &str| {
        json!({"index": 0, "rowPart": {"part": part, "of": 2, "text": "/data/text"},
               "data": {"meta": {"label": label, "tags": ["t"]}, "text": text}})
    };
    let pages = [
        json!({"results": [piece(1, "ab", "first")], "next": {"input": {"cursor": "c2"}}}),
        json!({"results": [piece(2, "cd", "")]}),
    ];
    let reply = join_pages("localFetch", &pages).expect("joined");
    let data = &reply["results"][0]["data"];
    assert_eq!(data["meta"]["label"], "first", "{reply}");
    assert_eq!(data["text"], "abcd", "{reply}");
    let other = [
        json!({"results": [piece(1, "ab", "first")], "next": {"input": {"cursor": "c2"}}}),
        json!({"results": [piece(2, "cd", "second")]}),
    ];
    assert!(join_pages("localFetch", &other).is_err());
}

/// Each page's `shared.data` is already in that page's rows, so the joined
/// reply states none: kept from page 1, it would restate every row's facts
/// and give a later page's rows facts their own page did not share.
#[test]
fn the_joined_reply_states_no_shared_data_its_rows_already_hold() {
    let pages = [
        json!({"shared": {"data": {"commitSha": "c", "worktree": "modified"}},
               "results": [{"index": 0, "data": {"a": 1}}], "next": {"input": {"cursor": "c2"}}}),
        json!({"shared": {"data": {"commitSha": "c"}}, "results": [{"index": 1, "data": {"a": 2}}]}),
    ];
    let reply = join_pages("localFetch", &pages).expect("joined");
    assert!(reply.get("shared").is_none(), "{reply}");
    assert_eq!(
        reply["results"],
        json!([
            {"index": 0, "data": {"a": 1, "commitSha": "c", "worktree": "modified"}},
            {"index": 1, "data": {"a": 2, "commitSha": "c"}},
        ]),
        "{reply}"
    );
}

/// A warning the rows of a later page share is stated by that page's
/// envelope alone, so the joined reply keeps every page's, each once.
#[test]
fn the_joined_reply_keeps_every_page_s_envelope_warnings_once() {
    let page = |index: u64, warnings: serde_json::Value| json!({"warnings": warnings, "results": [{"index": index, "data": {"a": index}}]});
    let pages = [
        page(0, json!(["said on every page"])),
        json!({"results": [{"index": 1, "data": {"a": 1}}]}),
        page(
            2,
            json!(["said on every page", "the rate limit resets at 10:00"]),
        ),
    ];
    let reply = join_pages("localFetch", &pages).expect("joined");
    assert_eq!(
        reply["warnings"],
        json!(["said on every page", "the rate limit resets at 10:00"]),
        "{reply}"
    );
    // A page that failed as a whole adds its warnings, replacing none.
    let failed = json!({"error": "gone", "errorCode": "x", "warnings": ["said by the failure"]});
    let stopped = join_pages("localFetch", &[pages[0].clone(), failed]).expect("joined");
    assert_eq!(
        stopped["warnings"],
        json!(["said on every page", "said by the failure"]),
        "{stopped}"
    );
    let quiet = join_pages("localFetch", &pages[1..2]).expect("joined");
    assert!(quiet.get("warnings").is_none(), "{quiet}");
}

/// A walk opened at a cursor inside a split row holds the row from that
/// piece on, while every later marker states the joined row's coordinates
/// (`continues.index` counts the elements the walk never read): each array
/// on a marker's route is read from where the opened piece began it. Here
/// the walk opens at part 2 of an advisory list whose part 1 held two
/// advisories, and later parts continue an advisory's nested `affected`.
#[test]
fn a_walk_opened_inside_a_row_joins_nested_continuations_by_the_rows_coordinates() {
    let affected = |name: &str, versions: &[&str]| json!({"name": name, "versions": versions});
    let pages = [
        json!({"results": [{"index": 0, "rowPart": {"part": 2, "of": 4},
            "data": {"advisories": [
                {"id": "A2", "affected": [affected("p", &["1"])]},
                {"id": "A3", "affected": [affected("p0", &["1"]), affected("p1", &["1"])]},
            ]}}], "next": {"input": {"cursor": "c3"}}}),
        json!({"results": [{"index": 0,
            "rowPart": {"part": 3, "of": 4, "continues": {"array": "/data/advisories/3/affected", "index": 1}},
            "data": {"advisories": [{"id": "", "affected": [affected("", &["2"]), affected("p2", &["1"])]}]}}],
            "next": {"input": {"cursor": "c4"}}}),
        json!({"results": [{"index": 0,
            "rowPart": {"part": 4, "of": 4, "continues": {"array": "/data/advisories/3/affected", "index": 2}},
            "data": {"advisories": [{"id": "", "affected": [affected("", &["2"])]}, {"id": "A4"}]}}]}),
    ];
    let reply = join_pages("securityCheck", &pages).expect("joined");
    assert_eq!(
        reply["results"][0]["data"]["advisories"],
        json!([
            {"id": "A2", "affected": [affected("p", &["1"])]},
            {"id": "A3", "affected": [affected("p0", &["1"]), affected("p1", &["1", "2"]), affected("p2", &["1", "2"])]},
            {"id": "A4"},
        ]),
        "{reply}"
    );
    // A marker that points before the opened piece's first element cannot
    // be this row.
    let mut before = pages.clone();
    before[1]["results"][0]["rowPart"]["continues"]["index"] = json!(0);
    before[1]["results"][0]["rowPart"]["continues"]["array"] = json!("/data/advisories/1/affected");
    assert!(join_pages("securityCheck", &before).is_err());
}

#[test]
fn join_pages_satisfies_shared_row_part_conformance_fixture() {
    let fixture_path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../../../test-utils/conformance/row-part-join.json");
    let raw = std::fs::read_to_string(&fixture_path)
        .unwrap_or_else(|err| panic!("read {}: {err}", fixture_path.display()));
    let fixture: serde_json::Value = serde_json::from_str(&raw).expect("valid conformance JSON");
    let cases = fixture["cases"].as_array().expect("cases array");
    assert!(!cases.is_empty(), "conformance fixture must contain cases");

    for case in cases {
        let id = case["id"].as_str().expect("case id");
        let tool = case["tool"].as_str().expect("case tool");
        let pages = case["pages"].as_array().expect("case pages");
        let outcome = join_pages(tool, pages);
        if let Some(expected_results) = case.get("expectedResults") {
            let reply = outcome.unwrap_or_else(|err| panic!("case {id} failed: {err}"));
            assert_eq!(&reply["results"], expected_results, "case {id}: {reply}");
        } else {
            let violation = &case["expectedViolation"];
            let code = violation["code"].as_str().expect("violation code");
            let pointer = violation["pointer"].as_str().expect("violation pointer");
            let err = outcome.expect_err(&format!("case {id} expected {code} error"));
            assert_eq!(code, "contextDisagrees", "case {id} unexpected code {code}");
            assert!(
                err.contains("disagrees") && err.contains(pointer),
                "case {id}: expected disagreement at {pointer}, got: {err}"
            );
        }
    }
}

#[test]
fn automatic_walk_only_advances_a_display_cursor_for_the_original_tool() {
    let tool = "localSearch";
    let next = json!({"tool":tool,"input":{"cursor":"page"}});
    assert_eq!(super::display_input(tool, &next), next.get("input"));
    for invalid in [
        json!({"tool":"localFetch","input":{"cursor":"page"}}),
        json!({"tool":tool,"input":{"cursor":""}}),
        json!({"tool":tool,"input":{"cursor":"page","queries":[]}}),
        json!({"tool":tool,"input":{"queries":[{}]}}),
    ] {
        assert!(super::display_input(tool, &invalid).is_none());
    }
}
