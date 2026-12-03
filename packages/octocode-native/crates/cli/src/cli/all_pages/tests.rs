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
