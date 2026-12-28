use super::*;
use crate::test_support::clock::paused;

#[test]
fn progress_tracker_caps_active_begin_tokens() {
    paused(|clock| async move {
        // A server that emits an unbounded stream of distinct begin tokens must
        // not grow the active set without limit.
        let tracker = ProgressTracker::new(clock.lsp());
        for index in 0..(MAX_ACTIVE_PROGRESS_TOKENS + 50) {
            tracker.on_begin(format!("token-{index}")).await;
        }
        assert_eq!(*tracker.count_rx.borrow(), MAX_ACTIVE_PROGRESS_TOKENS);
        assert_eq!(tracker.snapshot().len(), MAX_ACTIVE_PROGRESS_TOKENS);
    });
}

/// How long `wait_until_idle` waits, and what it reports, on paused time.
#[test]
fn progress_tracker_wait_is_bounded_by_settle_and_caller_timeout() {
    paused(|clock| async move {
        let cases = [
            // Never saw progress -> only the settle window elapsed.
            (
                "settle is bounded by the caller timeout",
                None,
                150,
                150,
                Readiness::SilentServer,
            ),
            // A server that indexes WITHOUT progress events gets the conservative
            // settle window, not an aggressive 100 ms one.
            (
                "full settle when no progress and ample timeout",
                None,
                10_000,
                2_000,
                Readiness::SilentServer,
            ),
            (
                "times out when a token never ends",
                Some("stuck"),
                300,
                300,
                Readiness::Timeout,
            ),
        ];
        for (case, token, timeout_ms, elapsed_ms, expected) in cases {
            let tracker = ProgressTracker::new(clock.lsp());
            if let Some(token) = token {
                tracker.on_begin(token.to_owned()).await;
            }
            let start = clock.now();
            let readiness = tracker.wait_until_idle(timeout_ms, STARTUP_SETTLE_MS).await;
            assert_eq!(
                clock.elapsed(start),
                Duration::from_millis(elapsed_ms),
                "{case}"
            );
            assert_eq!(readiness, expected, "{case}");
        }
    });
}

#[test]
fn startup_observes_a_load_that_finishes_before_the_waiter_wakes() {
    paused(|clock| async move {
        let tracker = ProgressTracker::new(clock.lsp());
        // Poll the readiness wait first, then deliver both frames in one turn.
        // The watch receiver sees only the final count of zero.
        let (readiness, ()) = tokio::join!(
            biased;
            tracker.wait_until_idle(5_000, STARTUP_SETTLE_MS),
            async {
                tracker.on_begin("indexing".to_owned()).await;
                tracker.on_end("indexing").await;
            }
        );
        assert_eq!(readiness, Readiness::ProgressIdle);
    });
}

#[test]
fn progress_tracker_waits_for_active_token_then_returns_idle() {
    paused(|clock| async move {
        let tracker = ProgressTracker::new(clock.lsp());
        let t = Arc::clone(&tracker);
        let task_clock = clock.clone();
        tokio::spawn(async move {
            t.on_begin("indexing".to_owned()).await;
            task_clock.sleep(Duration::from_millis(50)).await;
            t.on_end("indexing").await;
        });
        let readiness = tracker.wait_until_idle(5_000, STARTUP_SETTLE_MS).await;
        assert_eq!(*tracker.count_rx.borrow(), 0);
        assert_eq!(readiness, Readiness::ProgressIdle);
    });
}

#[test]
fn server_status_not_quiescent_holds_readiness_until_quiescent() {
    paused(|clock| async move {
        let tracker = ProgressTracker::new(clock.lsp());
        let status = Arc::clone(&tracker);
        let task_clock = clock.clone();
        tokio::spawn(async move {
            status.on_server_status(false, None).await;
            task_clock.sleep(Duration::from_millis(500)).await;
            status.on_server_status(true, None).await;
        });
        let started = clock.now();
        assert_eq!(
            tracker.wait_until_idle(5_000, STARTUP_SETTLE_MS).await,
            Readiness::ProgressIdle
        );
        assert!(clock.elapsed(started) >= Duration::from_millis(500));

        // Quiescent with nothing open is not activity, and never goes negative.
        let tracker = ProgressTracker::new(clock.lsp());
        tracker.on_server_status(true, None).await;
        assert_eq!(*tracker.count_rx.borrow(), 0);
        tracker.on_server_status(false, None).await;
        tracker.on_server_status(false, None).await;
        assert_eq!(
            *tracker.count_rx.borrow(),
            1,
            "one status token, not one per report"
        );
        assert_eq!(
            tracker.wait_until_idle(300, STARTUP_SETTLE_MS).await,
            Readiness::Timeout
        );
    });
}

#[test]
fn progress_tracker_completed_cycle_still_requires_quiescence() {
    paused(|clock| async move {
        let tracker = ProgressTracker::new(clock.lsp());
        tracker.on_begin("indexing".to_owned()).await;
        tracker.on_end("indexing").await;
        let started = clock.now();
        let readiness = tracker.wait_until_idle(5_000, STARTUP_SETTLE_MS).await;
        assert_eq!(readiness, Readiness::ProgressIdle);
        assert!(clock.elapsed(started) >= Duration::from_millis(200));
    });
}

#[test]
fn progress_tracker_cannot_confirm_idle_without_full_quiescence_budget() {
    paused(|clock| async move {
        let tracker = ProgressTracker::new(clock.lsp());
        tracker.on_begin("indexing".to_owned()).await;
        tracker.on_end("indexing").await;
        assert_eq!(
            tracker.wait_until_idle(20, STARTUP_SETTLE_MS).await,
            Readiness::Timeout
        );
    });
}

#[test]
fn progress_tracker_quiescence_restarts_for_a_followup_wave() {
    paused(|clock| async move {
        let tracker = ProgressTracker::new(clock.lsp());
        tracker.on_begin("first".to_owned()).await;
        tracker.on_end("first").await;
        let followup = Arc::clone(&tracker);
        let task_clock = clock.clone();
        tokio::spawn(async move {
            task_clock.sleep(Duration::from_millis(50)).await;
            followup.on_begin("second".to_owned()).await;
            task_clock.sleep(Duration::from_millis(200)).await;
            followup.on_end("second").await;
        });
        let started = clock.now();
        assert_eq!(
            tracker.wait_until_idle(2_000, STARTUP_SETTLE_MS).await,
            Readiness::ProgressIdle
        );
        assert!(clock.elapsed(started) >= Duration::from_millis(450));
    });
}

/// A project load much longer than the settle window is a progress wait,
/// not a settle: `wait_until_idle` lasts as long as the load and reports
/// `ProgressIdle`, never `SilentServer`.
#[test]
fn a_load_that_outlasts_the_settle_window_is_not_a_silent_server() {
    paused(|clock| async move {
        let tracker = ProgressTracker::new(clock.lsp());
        let server = Arc::clone(&tracker);
        let task_clock = clock.clone();
        tokio::spawn(async move {
            server.on_begin("load".to_owned()).await;
            task_clock.sleep(Duration::from_millis(9_300)).await;
            server.on_end("load").await;
        });
        let started = clock.now();
        assert_eq!(
            tracker.wait_until_idle(60_000, STARTUP_SETTLE_MS).await,
            Readiness::ProgressIdle
        );
        assert!(clock.elapsed(started) >= Duration::from_millis(9_300));
    });
}

/// A wait owed nothing (`settle_ms` 0 after a load the startup wait
/// already confirmed) returns at once as `SilentServer`: "not confirmed
/// by this wait", not "the server never reported progress". A caller
/// must not report it as the server's readiness over the startup
/// wait's `ProgressIdle`.
#[test]
fn a_wait_owed_nothing_returns_at_once_without_confirming() {
    paused(|clock| async move {
        let tracker = ProgressTracker::new(clock.lsp());
        tracker.on_begin("load".to_owned()).await;
        tracker.on_end("load").await;
        let observed = tracker.subscribe();
        let started = clock.now();
        assert_eq!(
            tracker.wait_until_idle_after(observed, 0, 60_000).await,
            Readiness::SilentServer
        );
        assert_eq!(clock.elapsed(started), Duration::ZERO);
    });
}

/// rust-analyzer's cache priming warms an index every query already works
/// without, and it reports `quiescent:false` while it runs: with priming the
/// only work left, the server can answer, so it is not "still loading". Any
/// other work, or a bare `quiescent:false`, is.
#[test]
fn cache_priming_alone_is_not_work_that_blocks_an_answer() {
    paused(|clock| async move {
        let tracker = ProgressTracker::new(clock.lsp());
        tracker.on_server_status(false, None).await;
        assert!(tracker.has_active(), "loading, no priming: busy");
        tracker.on_begin(CACHE_PRIMING_TOKEN.to_owned()).await;
        assert!(!tracker.has_active(), "only priming is open");
        tracker
            .on_begin("rustAnalyzer/Roots Scanned".to_owned())
            .await;
        assert!(tracker.has_active(), "a reload during priming is work");
        tracker.on_end("rustAnalyzer/Roots Scanned").await;
        assert!(!tracker.has_active());
        tracker.on_end(CACHE_PRIMING_TOKEN).await;
        assert!(
            tracker.has_active(),
            "status still not quiescent without priming"
        );
        tracker.on_server_status(true, None).await;
        assert!(!tracker.has_active());
        // Priming on a server that sends no status is no work either.
        tracker.on_begin(CACHE_PRIMING_TOKEN.to_owned()).await;
        assert!(!tracker.has_active());
    });
}

/// What the server says about each piece of open work stays with it: the
/// `begin` title, the latest `report` message and percentage, and how long it
/// has been open, oldest first. A report without a message keeps the last
/// one; an ended token, or a report for one that never began, names nothing.
#[test]
fn snapshot_names_each_open_work_with_its_latest_report() {
    paused(|clock| async move {
        let tracker = ProgressTracker::new(clock.lsp());
        let notice = |value: serde_json::Value| value;
        tracker
            .on_progress(
                "index".to_owned(),
                &notice(serde_json::json!({"kind": "begin", "title": "Indexing", "percentage": 0})),
            )
            .await;
        clock.sleep(Duration::from_secs(5)).await;
        tracker
            .on_progress(
                "roots".to_owned(),
                &notice(serde_json::json!({"kind": "begin", "title": "Roots Scanned", "message": "0/3"})),
            )
            .await;
        tracker
            .on_progress(
                "index".to_owned(),
                &notice(serde_json::json!({"kind": "report", "message": "340/812\n(core)", "percentage": 41.6})),
            )
            .await;
        tracker
            .on_progress(
                "roots".to_owned(),
                &notice(serde_json::json!({"kind": "report", "percentage": 50})),
            )
            .await;
        tracker
            .on_progress(
                "ghost".to_owned(),
                &notice(serde_json::json!({"kind": "report", "message": "never began"})),
            )
            .await;
        clock.sleep(Duration::from_secs(2)).await;
        assert_eq!(
            tracker.snapshot(),
            vec![
                OpenWork {
                    title: "Indexing".to_owned(),
                    message: Some("340/812 (core)".to_owned()),
                    percentage: Some(42),
                    elapsed: Duration::from_secs(7),
                },
                OpenWork {
                    title: "Roots Scanned".to_owned(),
                    message: Some("0/3".to_owned()),
                    percentage: Some(50),
                    elapsed: Duration::from_secs(2),
                },
            ]
        );
        tracker
            .on_progress(
                "index".to_owned(),
                &notice(serde_json::json!({"kind": "end"})),
            )
            .await;
        let open = tracker.snapshot();
        assert_eq!(open.len(), 1, "{open:?}");
        assert_eq!(open[0].title, "Roots Scanned");
        assert!(tracker.has_active());
    });
}

/// rust-analyzer's `quiescent:false` status is open work like a token: it
/// shows as [`NOT_QUIESCENT`] with the status message, keeps the time it
/// began across repeated statuses, and leaves at `quiescent:true`.
#[test]
fn a_not_quiescent_status_is_open_work_named_by_its_message() {
    paused(|clock| async move {
        let tracker = ProgressTracker::new(clock.lsp());
        tracker
            .on_server_status(false, Some("Loading workspace"))
            .await;
        clock.sleep(Duration::from_secs(3)).await;
        tracker.on_server_status(false, Some("Fetching")).await;
        clock.sleep(Duration::from_secs(1)).await;
        assert_eq!(
            tracker.snapshot(),
            vec![OpenWork {
                title: NOT_QUIESCENT.to_owned(),
                message: Some("Fetching".to_owned()),
                percentage: None,
                elapsed: Duration::from_secs(4),
            }]
        );
        tracker.on_server_status(true, None).await;
        assert!(tracker.snapshot().is_empty());
    });
}

/// A server's text is bounded: each title and message keeps at most
/// [`MAX_WORK_TEXT_CHARS`] characters, however long the server sends it.
#[test]
fn open_work_text_is_bounded() {
    paused(|clock| async move {
        let tracker = ProgressTracker::new(clock.lsp());
        let long = "x".repeat(MAX_WORK_TEXT_CHARS * 4);
        tracker
            .on_progress(
                "load".to_owned(),
                &serde_json::json!({"kind": "begin", "title": long, "message": long}),
            )
            .await;
        let open = tracker.snapshot();
        assert_eq!(open[0].title.chars().count(), MAX_WORK_TEXT_CHARS);
        assert_eq!(
            open[0].message.as_deref().map(|text| text.chars().count()),
            Some(MAX_WORK_TEXT_CHARS)
        );
    });
}
