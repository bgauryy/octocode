use super::*;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

#[test]
fn finds_lookaround_and_multiline_ranges_in_original_bytes() {
    let text = "let a = 1;\nfn alpha() {\n  beta()\n}\n";
    let ranges = pcre2_find_ranges(r"(?<=fn )alpha", false, text, 100).expect("ranges");
    assert_eq!(ranges, vec![(14, 19)]);
    assert_eq!(&text[14..19], "alpha");
    let multiline =
        pcre2_find_ranges(r"alpha\(\) \{\n\s+beta", false, text, 100).expect("multiline");
    assert_eq!(multiline.len(), 1);
    assert_eq!(&text[multiline[0].0..multiline[0].1], "alpha() {\n  beta");
    // ^ anchors per line.
    assert_eq!(
        pcre2_find_ranges("^fn", false, text, 100).expect("anchor"),
        vec![(11, 13)]
    );
}

#[test]
fn case_and_backreferences_follow_the_flags() {
    let text = "Foo foo FOO abab";
    assert_eq!(
        pcre2_find_ranges("foo", true, text, 100)
            .expect("caseless")
            .len(),
        3
    );
    assert_eq!(
        pcre2_find_ranges("foo", false, text, 100).expect("sensitive"),
        vec![(4, 7)]
    );
    assert_eq!(
        pcre2_find_ranges(r"(ab)\1", false, text, 100).expect("backref"),
        vec![(12, 16)]
    );
    assert_eq!(
        pcre2_find_ranges("o", true, text, 2).expect("capped").len(),
        2
    );
}

#[test]
fn a_scan_offers_matches_until_its_sink_stops_it() {
    struct StopAfter(usize, Vec<(usize, usize)>);
    impl SpanSink for StopAfter {
        fn accept(&mut self, span: (usize, usize)) -> bool {
            self.1.push(span);
            self.1.len() < self.0
        }
    }
    let sink = pcre2_scan_ranges("o", false, "o o o o", &[], StopAfter(3, vec![])).unwrap();
    assert_eq!(sink.1, vec![(0, 1), (2, 3), (4, 5)]);
}

#[test]
fn invalid_patterns_and_cancellations_are_typed_and_inline() {
    assert!(matches!(
        pcre2_find_ranges("(", false, "x", 10),
        Err(Pcre2RangesError::InvalidPattern(_))
    ));
    let cancelled = AtomicBool::new(true);
    let started = Instant::now();
    let result = pcre2_scan_ranges_cancellable(
        "a",
        false,
        &"a".repeat(1 << 16),
        &[],
        CappedSpans::new(usize::MAX),
        &|| cancelled.load(Ordering::Relaxed),
    )
    .map(CappedSpans::into_spans);
    assert!(
        matches!(&result, Err(Pcre2RangesError::Unavailable(message)) if message.contains("cancelled")),
        "{result:?}"
    );
    assert!(started.elapsed() < Duration::from_millis(10));
}

/// A pattern that compiles and then hits PCRE2's native matching limit is told
/// from a scan that could not run: the caller changes the pattern.
#[test]
fn a_matching_limit_names_the_pattern_and_the_other_engine() {
    let text = format!("{}b", "a".repeat(60_000));
    let started = Instant::now();
    let error = pcre2_find_ranges("(a+)+$", false, &text, 10).unwrap_err();
    assert!(
        matches!(&error, Pcre2RangesError::PatternLimit(message)
            if message.contains("limit") && message.contains(PatternSyntax::Regex.as_query())),
        "{error:?}"
    );
    assert!(
        started.elapsed() < Duration::from_secs(2),
        "match_limit should fail fast, took {:?}",
        started.elapsed()
    );
}

/// A pattern that stays below per-match `PCRE2_MATCH_LIMIT` on each line yet
/// repeats expensive backtracking across thousands of matches must trip the
/// cumulative callout budget and surface `Pcre2RangesError::PatternLimit`
/// (distinct from caller cancellation `Unavailable`).
#[test]
fn repeated_multi_match_backtracking_hits_cumulative_pattern_limit() {
    // Each line of 18 'a's + "!x\n" backtracks ~2^18 (~262k) steps before
    // matching `x` (< 1,000,000 per-call match_limit), so without a cumulative
    // budget 20,000 lines would execute billions of backtracking steps.
    let text = format!("{}!x\n", "a".repeat(18)).repeat(20_000);
    let started = Instant::now();
    let error = pcre2_scan_ranges("(a+)+b|x", false, &text, &[], CappedSpans::new(usize::MAX))
        .map(CappedSpans::into_spans)
        .unwrap_err();
    assert!(
        matches!(&error, Pcre2RangesError::PatternLimit(message)
            if message.contains("limit") && message.contains(PatternSyntax::Regex.as_query())),
        "{error:?}"
    );
    assert!(
        started.elapsed() < Duration::from_secs(2),
        "cumulative callout budget should stop multi-match DoS fast, took {:?}",
        started.elapsed()
    );
}

/// A match a redaction's own placeholder makes is none, as on the Rust
/// path; a match holding the whole placeholder counts.
#[test]
fn matches_of_written_text_are_not_the_sources() {
    let text = "a [REDACTED-X] b REDACTED ] [REDACTED]";
    let written = [2..14, 28..38];
    let scan = |pattern: &str| {
        pcre2_scan_ranges(pattern, false, text, &written, CappedSpans::new(usize::MAX))
            .map(CappedSpans::into_spans)
            .expect("scan")
    };
    assert_eq!(scan("REDACTED"), vec![(17, 25)]);
    assert_eq!(scan(r"(?<=\[)RED"), Vec::<(usize, usize)>::new());
    assert_eq!(scan(r"\]"), vec![(26, 27)]);
    assert_eq!(
        scan(r"a .* b"),
        pcre2_find_ranges(r"a .* b", false, text, usize::MAX).expect("scan")
    );
}
