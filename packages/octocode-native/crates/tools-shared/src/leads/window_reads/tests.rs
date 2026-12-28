use super::*;

/// Every line a span names is read once: overlapping and touching spans of
/// one file join into one range, apart ones stay apart, and each file is its
/// own query, read as written (`view: content`): a server that minifies by
/// default would otherwise serve the window's lines without comments or
/// indentation.
#[test]
fn each_line_of_every_span_is_read_once() {
    let spans = |list: &[(u32, u32)]| list.iter().copied().collect::<BTreeSet<_>>();
    let calls = window_reads([
        ("a.js".to_owned(), spans(&[(1, 1), (1, 3), (4, 4), (9, 9)])),
        ("b.js".to_owned(), spans(&[(2, 2)])),
    ]);
    assert_eq!(calls.len(), 1, "{calls:?}");
    let (channel, call) = &calls[0];
    assert_eq!(channel, CHANNEL);
    assert_eq!(call["tool"], "localFetch", "{call}");
    let queries = call["input"]["queries"].as_array().expect("queries");
    assert_eq!(queries.len(), 2, "{call}");
    assert_eq!(
        queries[0],
        json!({"path":"a.js","view":"content","ranges":[{"startLine":1,"endLine":4},{"startLine":9,"endLine":9}]})
    );
    assert_eq!(
        queries[1],
        json!({"path":"b.js","view":"content","ranges":[{"startLine":2,"endLine":2}]})
    );
    assert!(window_reads(Vec::new()).is_empty());
}
