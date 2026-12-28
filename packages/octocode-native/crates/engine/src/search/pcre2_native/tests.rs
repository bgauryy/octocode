use super::*;
use std::sync::{Barrier, Mutex};
use std::time::Duration;

fn default_builder() -> Pcre2MatcherBuilder {
    let mut b = Pcre2MatcherBuilder::new();
    b.utf(true)
        .ucp(true)
        .jit_if_available(true)
        .auto_callout(true);
    b
}

#[test]
fn matches_lookaround_backrefs_flags_captures_and_unicode() {
    // Lookbehind + lookahead + named captures
    let m = default_builder()
        .build(r"(?<=fn )(?P<name>\w+)(?=\()")
        .expect("compile");
    let mut caps = m.new_captures().expect("caps");
    assert!(
        m.captures_at(b"pub fn alpha(x: u32)", 0, &mut caps)
            .expect("match")
    );
    let idx = m.capture_index("name").expect("named capture");
    assert_eq!(caps.get(idx), Some(Match::new(7, 12)));
    assert_eq!(m.capture_count(), 2);

    // Backreference
    let m = default_builder().build(r"(\w+)=\1").expect("compile");
    assert_eq!(
        m.find(b"x=y foo=foo").expect("match"),
        Some(Match::new(4, 11))
    );

    // Smart case: lowercase pattern matches case-insensitively, uppercase stays sensitive
    let mut b = default_builder();
    b.case_smart(true);
    assert!(
        b.build("hello")
            .expect("lower")
            .is_match(b"HELLO")
            .expect("match")
    );
    assert!(
        !b.build("Hello")
            .expect("mixed")
            .is_match(b"HELLO")
            .expect("match")
    );

    // Word boundary (matches non-word tokens like `-2`, matching grep-pcre2)
    let mut b = default_builder();
    b.word(true);
    let m = b.build("-2").expect("word");
    assert!(m.is_match(b"foo -2 bar").expect("match"));
    assert!(!m.is_match(b"foo-2bar").expect("match"));

    // Multiline + CRLF
    let mut b = default_builder();
    b.multi_line(true).crlf(true);
    let m = b.build("^abc$").expect("crlf");
    assert_eq!(
        m.find(b"x\r\nabc\r\ny").expect("match"),
        Some(Match::new(3, 6))
    );

    // Dotall
    let mut b = default_builder();
    b.dotall(true);
    assert!(
        b.build("a.b")
            .expect("dotall")
            .is_match(b"a\nb")
            .expect("match")
    );
    let mut b = default_builder();
    b.dotall(false);
    assert!(
        !b.build("a.b")
            .expect("no dotall")
            .is_match(b"a\nb")
            .expect("match")
    );

    // Unicode UCP + emoji + invalid UTF-8 bytes handled without error/UB
    let m = default_builder().build(r"\w+").expect("ucp");
    assert_eq!(
        m.find("βγδ".as_bytes()).expect("match"),
        Some(Match::new(0, 6))
    );
    let m = default_builder().build("ok").expect("invalid utf8");
    assert_eq!(
        m.find(b"\xff\xfeok\x80").expect("match"),
        Some(Match::new(2, 4))
    );
}

#[test]
fn handles_empty_subjects_empty_patterns_and_zero_width_iteration() {
    let m = default_builder().build("").expect("empty pattern");
    assert_eq!(m.find(b"").expect("empty subject"), Some(Match::new(0, 0)));

    let mut b = default_builder();
    b.multi_line(true);
    let m = b.build("^").expect("anchor");
    let mut spans = Vec::new();
    m.find_iter(b"\na\n\n", |found| {
        spans.push((found.start(), found.end()));
        true
    })
    .expect("iter");
    assert_eq!(spans, vec![(0, 0), (1, 1), (3, 3)]);
}

#[test]
fn enforces_match_limit_depth_limit_heap_limit_and_jit_stack_limit() {
    // 1. match_limit on ReDoS `(a+)+$`
    let m = default_builder().build("(a+)+$").expect("compile");
    let hay = format!("{}!", "a".repeat(40));
    let started = Instant::now();
    let err = m.find(hay.as_bytes()).unwrap_err();
    assert_eq!(err.kind(), Pcre2ErrorKind::Limit, "{err:?}");
    assert!(
        matches!(
            err.code(),
            pcre2_sys::PCRE2_ERROR_MATCHLIMIT | pcre2_sys::PCRE2_ERROR_JIT_STACKLIMIT
        ),
        "{err:?}"
    );
    assert!(
        started.elapsed() < Duration::from_secs(2),
        "match_limit must fail fast, took {:?}",
        started.elapsed()
    );

    // 2. depth_limit (interpreter mode so depth_limit is directly exercised)
    let mut b = Pcre2MatcherBuilder::new();
    b.utf(true)
        .ucp(true)
        .jit_if_available(false)
        .limits(Pcre2Limits {
            match_limit: PCRE2_MATCH_LIMIT,
            depth_limit: 8,
            heap_limit_kib: PCRE2_HEAP_LIMIT_KIB,
            max_jit_stack_bytes: PCRE2_MAX_JIT_STACK_BYTES,
        });
    let m = b.build(r"a(?R)?b").expect("recursive");
    let deep = format!("{}{}", "a".repeat(30), "b".repeat(30));
    let err = m.find(deep.as_bytes()).unwrap_err();
    assert_eq!(err.kind(), Pcre2ErrorKind::Limit, "{err:?}");
    assert_eq!(err.code(), pcre2_sys::PCRE2_ERROR_DEPTHLIMIT, "{err:?}");

    // 3. heap_limit (interpreter mode with tight KiB ceiling)
    let mut b = Pcre2MatcherBuilder::new();
    b.utf(true)
        .ucp(true)
        .jit_if_available(false)
        .limits(Pcre2Limits {
            match_limit: PCRE2_MATCH_LIMIT,
            depth_limit: 100_000,
            heap_limit_kib: 1,
            max_jit_stack_bytes: PCRE2_MAX_JIT_STACK_BYTES,
        });
    let m = b.build(r"a(?R)?b").expect("recursive");
    let deep = format!("{}{}", "a".repeat(200), "b".repeat(200));
    let err = m.find(deep.as_bytes()).unwrap_err();
    assert_eq!(err.kind(), Pcre2ErrorKind::Limit, "{err:?}");
    assert_eq!(err.code(), pcre2_sys::PCRE2_ERROR_HEAPLIMIT, "{err:?}");

    // 4. Tight JIT stack limit
    let mut b = Pcre2MatcherBuilder::new();
    b.utf(true)
        .ucp(true)
        .jit_if_available(true)
        .limits(Pcre2Limits {
            match_limit: u32::MAX,
            depth_limit: PCRE2_DEPTH_LIMIT,
            heap_limit_kib: PCRE2_HEAP_LIMIT_KIB,
            max_jit_stack_bytes: 1,
        });
    let m = b.build(r"((((\w{10})){100}))+").expect("jit stack");
    if m.is_jit_compiled() {
        let hay = "A".repeat(10_000);
        if let Err(err) = m.find(hay.as_bytes()) {
            assert_eq!(err.kind(), Pcre2ErrorKind::Limit, "{err:?}");
            assert_eq!(err.code(), pcre2_sys::PCRE2_ERROR_JIT_STACKLIMIT, "{err:?}");
        }
    }
}

/// Prove empirically that `PCRE2_AUTO_CALLOUT` works with JIT enabled and
/// aborts an exponential ReDoS match inline in `< 10 ms` once the lock-free
/// `AtomicBool` flips, with zero orphaned threads.
#[test]
fn lock_free_callout_cancels_redos_inline_under_10ms_with_jit() {
    let mut b = default_builder();
    // Raise match_limit far above what could finish naturally so ONLY the
    // cancellation callout can stop `(a+)+$` on 60 'a's + '!'.
    b.limits(Pcre2Limits {
        match_limit: u32::MAX,
        depth_limit: PCRE2_DEPTH_LIMIT,
        heap_limit_kib: PCRE2_HEAP_LIMIT_KIB,
        max_jit_stack_bytes: PCRE2_MAX_JIT_STACK_BYTES,
    });
    let matcher = b.build("(a+)+$").expect("compile");
    let hay = format!("{}!", "a".repeat(60));
    let stop = Arc::new(AtomicBool::new(false));
    let flipped_at = Arc::new(Mutex::new(None::<Instant>));
    let ready = Arc::new(Barrier::new(2));

    let stop_bg = Arc::clone(&stop);
    let flipped_bg = Arc::clone(&flipped_at);
    let ready_bg = Arc::clone(&ready);
    let trigger = std::thread::spawn(move || {
        ready_bg.wait();
        std::thread::sleep(Duration::from_millis(2));
        *flipped_bg.lock().unwrap() = Some(Instant::now());
        stop_bg.store(true, Ordering::Release);
    });

    ready.wait();
    let probe = CancelProbe {
        stop: Some(&stop),
        ..CancelProbe::default()
    };
    let err = matcher
        .find_at_with_cancel(hay.as_bytes(), 0, probe)
        .unwrap_err();
    let stopped_at = Instant::now();
    trigger.join().expect("trigger joined");

    assert_eq!(err.kind(), Pcre2ErrorKind::Cancelled, "{err:?}");
    let flipped = flipped_at.lock().unwrap().expect("flipped timestamp");
    let latency = stopped_at.saturating_duration_since(flipped);
    assert!(
        latency < Duration::from_millis(10),
        "callout cancellation took {latency:?} (jit={}), expected < 10ms",
        matcher.is_jit_compiled()
    );
}

#[test]
fn pre_cancelled_probe_and_panicking_closure_abort_safely() {
    let matcher = default_builder().build("abc").expect("compile");

    let stop = AtomicBool::new(true);
    let err = matcher
        .find_at_with_cancel(
            b"abc",
            0,
            CancelProbe {
                stop: Some(&stop),
                ..CancelProbe::default()
            },
        )
        .unwrap_err();
    assert_eq!(err.kind(), Pcre2ErrorKind::Cancelled);

    // Panicking closure must not unwind across `extern "C"`.
    let panicker = || -> bool { panic!("simulated cancel panic") };
    let err = matcher
        .find_at_with_cancel(
            b"abc",
            0,
            CancelProbe {
                cancelled: Some(&panicker),
                ..CancelProbe::default()
            },
        )
        .unwrap_err();
    assert_eq!(err.kind(), Pcre2ErrorKind::Cancelled);
}

#[test]
fn shared_and_cloned_matchers_are_thread_safe() {
    let matcher = Arc::new(default_builder().build(r"(?<=id=)\d+").expect("compile"));
    let hay = Arc::new("x id=10 y id=200 z id=3000".as_bytes().to_vec());
    std::thread::scope(|s| {
        for _ in 0..8 {
            let shared = Arc::clone(&matcher);
            let cloned = (*matcher).clone();
            let hay = Arc::clone(&hay);
            s.spawn(move || {
                for _ in 0..200 {
                    let mut a = Vec::new();
                    shared
                        .find_iter(&hay, |m| {
                            a.push((m.start(), m.end()));
                            true
                        })
                        .expect("shared");
                    let mut b = Vec::new();
                    cloned
                        .find_iter(&hay, |m| {
                            b.push((m.start(), m.end()));
                            true
                        })
                        .expect("cloned");
                    assert_eq!(a, vec![(5, 7), (13, 16), (22, 26)]);
                    assert_eq!(b, a);
                }
            });
        }
    });
}

/// Regression for uninitialized ovector reads: `new_captures()` before any
/// match, and after a non-match (following a prior match), must initialize and
/// reset every capture slot cleanly to `None`.
#[test]
fn captures_are_initialized_before_match_and_cleared_after_non_match() {
    let m = default_builder()
        .build(r"(?P<a>foo)(?:(bar)|(baz))?")
        .expect("compile");
    let mut caps = m.new_captures().expect("caps");
    assert_eq!(caps.len(), 4);
    assert!(!format!("{caps:?}").is_empty());
    for i in 0..caps.len() {
        assert_eq!(caps.get(i), None, "slot {i} before first match");
    }

    assert!(m.captures_at(b"foobar", 0, &mut caps).expect("match 1"));
    assert_eq!(caps.get(0), Some(Match::new(0, 6)));
    assert_eq!(caps.get(1), Some(Match::new(0, 3)));
    assert_eq!(caps.get(2), Some(Match::new(3, 6)));
    assert_eq!(caps.get(3), None);

    // Next match omits optional group 2: slot 2 must not leak from prior match.
    assert!(m.captures_at(b"foo", 0, &mut caps).expect("match 2"));
    assert_eq!(caps.get(0), Some(Match::new(0, 3)));
    assert_eq!(caps.get(1), Some(Match::new(0, 3)));
    assert_eq!(caps.get(2), None);
    assert_eq!(caps.get(3), None);

    // Non-match must clear every capture slot.
    assert!(!m.captures_at(b"zzz", 0, &mut caps).expect("non-match"));
    assert!(!format!("{caps:?}").is_empty());
    for i in 0..caps.len() {
        assert_eq!(caps.get(i), None, "slot {i} after non-match");
    }
}

/// Regression for zero-width iteration and mid-UTF-8-codepoint offsets under
/// JIT vs interpreter and CRLF `\r\n` handling: every emitted span must lie on
/// valid UTF-8 char boundaries, never split `\r\n`, and match identically with
/// JIT enabled vs disabled.
#[test]
fn zero_width_iteration_and_mid_utf8_offsets_match_between_jit_and_interpreter() {
    let build = |pattern: &str, jit: bool| {
        let mut b = Pcre2MatcherBuilder::new();
        b.utf(true)
            .ucp(true)
            .multi_line(true)
            .crlf(true)
            .jit_if_available(jit)
            .auto_callout(true);
        b.build(pattern).expect("compile")
    };
    let collect = |matcher: &Pcre2Matcher, text: &str| {
        let mut spans = Vec::new();
        matcher
            .find_iter(text.as_bytes(), |found| {
                assert!(
                    text.is_char_boundary(found.start()) && text.is_char_boundary(found.end()),
                    "non-UTF8 boundary {:?} in {text:?}",
                    found
                );
                // Must never land between `\r` and `\n`.
                let bytes = text.as_bytes();
                for offset in [found.start(), found.end()] {
                    if offset > 0 && offset < bytes.len() {
                        assert!(
                            !(bytes[offset - 1] == b'\r' && bytes[offset] == b'\n'),
                            "split CRLF at offset {offset} in {text:?}"
                        );
                    }
                }
                spans.push((found.start(), found.end()));
                true
            })
            .expect("find_iter");
        spans
    };

    let patterns = ["", "a*", "^", "$", r"\b", r"(?=\w)"];
    let inputs = ["βγ", "😀", "a\r\nb\r\n"];

    for pattern in patterns {
        let jit = build(pattern, true);
        let interp = build(pattern, false);
        for input in inputs {
            let jit_spans = collect(&jit, input);
            let interp_spans = collect(&interp, input);
            assert_eq!(
                jit_spans, interp_spans,
                "JIT vs interpreter mismatch for pattern {pattern:?} on {input:?}"
            );
        }
        // Direct `find_at` / `captures_at` from every byte offset (including
        // mid-UTF-8 continuation bytes) must also agree between JIT and
        // interpreter.
        for input in ["βγ", "😀"] {
            let bytes = input.as_bytes();
            for at in 0..=bytes.len() {
                let jit_m = jit.find_at(bytes, at).expect("jit find_at");
                let interp_m = interp.find_at(bytes, at).expect("interp find_at");
                assert_eq!(
                    jit_m, interp_m,
                    "find_at mismatch for {pattern:?} on {input:?} at byte {at}"
                );
                let mut jit_caps = jit.new_captures().expect("jit caps");
                let mut interp_caps = interp.new_captures().expect("interp caps");
                let j_ok = jit
                    .captures_at(bytes, at, &mut jit_caps)
                    .expect("jit caps_at");
                let i_ok = interp
                    .captures_at(bytes, at, &mut interp_caps)
                    .expect("interp caps_at");
                assert_eq!(j_ok, i_ok);
                assert_eq!(jit_caps.get(0), interp_caps.get(0));
            }
        }
    }
}

#[test]
fn fast_tier_runs_normal_patterns_without_callout_and_promotes_on_backtracking() {
    let normal = default_builder()
        .build(r"(?<=fn )\w+(?=\()")
        .expect("compile normal");
    let stop = AtomicBool::new(false);
    let probe = CancelProbe {
        stop: Some(&stop),
        ..CancelProbe::default()
    };
    let found = normal
        .find_at_with_cancel(b"pub fn execute_query(x: usize) {}", 0, probe)
        .expect("match")
        .expect("some");
    assert_eq!(
        &b"pub fn execute_query(x: usize) {}"[found.start()..found.end()],
        b"execute_query"
    );
    assert!(
        !normal.is_promoted_to_callout(),
        "normal PCRE2 pattern must stay on fast_code without promotion"
    );
    assert!(
        !normal.has_compiled_callout(),
        "normal PCRE2 pattern must not lazily compile callout_code"
    );

    // Backtracking past FAST_MATCH_LIMIT promotes to callout_code and still
    // succeeds when below full PCRE2_MATCH_LIMIT, while enforcing limits on
    // catastrophic inputs.
    let backtracker = default_builder().build("(a+)+b|x").expect("compile");
    let medium = format!("{}!x", "a".repeat(18));
    let hit = backtracker
        .find_at_with_cancel(medium.as_bytes(), 0, probe)
        .expect("succeeds under full match_limit after promotion")
        .expect("matches x");
    assert_eq!(&medium.as_bytes()[hit.start()..hit.end()], b"x");
    assert!(
        backtracker.is_promoted_to_callout(),
        "pattern exceeding FAST_MATCH_LIMIT must promote to callout_code"
    );
    assert!(
        backtracker.has_compiled_callout(),
        "callout_code must be compiled lazily upon promotion"
    );

    // Catastrophic backtracking on the promoted matcher fails fast under full limits.
    let catastrophic = format!("{}!", "a".repeat(30));
    let err = backtracker
        .find_at_with_cancel(catastrophic.as_bytes(), 0, probe)
        .unwrap_err();
    assert_eq!(err.kind(), Pcre2ErrorKind::Limit, "{err:?}");
}

#[test]
fn callout_budget_cannot_be_bypassed_by_repeated_sub_limit_fast_matches() {
    use std::sync::atomic::AtomicU64;

    // `(a+)+b|x` on `"aaaaaaaaaaaa!x"` takes ~4,000 steps per match — well under
    // `FAST_MATCH_LIMIT = 50_000`, so without the budgeted fast-tier guard each
    // match would only charge `1` against `CalloutBudget` and bypass it by
    // thousands of times.
    let matcher = default_builder().build("(a+)+b|x").expect("compile");
    let segment = format!("{}!x", "a".repeat(12));
    let subject = segment.repeat(100);
    let used = AtomicU64::new(0);
    let exceeded = AtomicBool::new(false);
    let probe = CancelProbe {
        callout_budget: Some(CalloutBudget {
            used: &used,
            limit: 10_000,
            exceeded: &exceeded,
        }),
        ..CancelProbe::default()
    };
    let res: Result<Result<(), ()>, Pcre2Error> =
        matcher.try_find_iter_at_with_cancel(subject.as_bytes(), 0, probe, |_| Ok(true));
    let err = res.expect_err("must trip cumulative CalloutBudget");
    assert_eq!(err.kind(), Pcre2ErrorKind::Limit, "{err:?}");
    assert!(exceeded.load(Ordering::Acquire));
    assert!(
        matcher.has_compiled_callout(),
        "budgeted backtracking scan must escalate to callout_code"
    );
}

#[test]
fn large_subject_with_active_cancel_probe_routes_to_callout_and_aborts() {
    // Possessive UCP scan over a > 8 KiB single line takes very few backtrack
    // steps yet many callouts; routing subjects > 8 KiB to callout_code when a
    // cancel probe is active guarantees prompt abort without stalling.
    let matcher = default_builder().build(r"\w++NOMATCH").expect("compile");
    let large_line = "a".repeat(32 * 1024);
    let stop = AtomicBool::new(false);
    let probe = CancelProbe {
        stop: Some(&stop),
        ..CancelProbe::default()
    };
    let res = matcher
        .find_at_with_cancel(large_line.as_bytes(), 0, probe)
        .expect("no match");
    assert!(res.is_none());
    assert!(
        matcher.has_compiled_callout(),
        "subjects > 8 KiB with an active CancelProbe must run on callout_code"
    );
    assert!(
        !matcher.is_promoted_to_callout(),
        "large-subject bypass must not permanently demote small-line fast tier"
    );

    // Pre-raised stop aborts immediately with Cancelled.
    stop.store(true, Ordering::Release);
    let err = matcher
        .find_at_with_cancel(large_line.as_bytes(), 0, probe)
        .unwrap_err();
    assert_eq!(err.kind(), Pcre2ErrorKind::Cancelled, "{err:?}");
}
