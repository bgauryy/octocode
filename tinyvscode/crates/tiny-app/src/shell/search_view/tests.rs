use std::sync::atomic::Ordering;
use std::time::Duration;

use tiny_core::search::{Match, Summary};

use super::{CONTEXT_CHARS, Progress, Row, SearchState, Shown};

fn found(path: &str, line: u32) -> Match {
    Match {
        path: path.into(),
        line,
        text: String::new(),
        hit: None,
    }
}

#[test]
fn a_result_line_shows_its_match_with_some_context_before_it() {
    // Leading blanks go; the match is where the search found it.
    let shown = Shown::of("    let Value = 1;", Some((8, 13)));
    assert_eq!(shown.from, 4);
    assert_eq!(shown.hit, Some((8, 13)));

    // A match far into the line keeps CONTEXT_CHARS characters before it; a nearer one
    // keeps the whole line.
    let at = CONTEXT_CHARS + 1;
    let near = format!("{}needle", "x".repeat(at));
    assert_eq!(Shown::of(&near, Some((at, at + 6))).from, 0);
    let at = 3 * CONTEXT_CHARS;
    let line = format!("{}needle", "x".repeat(at));
    let shown = Shown::of(&line, Some((at, at + 6)));
    let (at, end) = shown.hit.unwrap();
    assert_eq!(&line[at..end], "needle");
    assert_eq!(line[shown.from..at].chars().count(), CONTEXT_CHARS);

    // No match, or an empty one (a regular expression such as `x*`), is not highlighted.
    assert_eq!(Shown::of("  text", None), Shown { from: 2, hit: None });
    assert_eq!(Shown::of("  text", Some((3, 3))).hit, None);
}

#[test]
fn results_group_by_file_and_stale_batches_are_dropped() {
    let mut state = SearchState::default();
    let current = state.generation.fetch_add(1, Ordering::Relaxed) + 1;
    state.add(current, vec![found("a.rs", 1), found("a.rs", 7)]);
    // The next batch continues the same file, then starts another.
    state.add(current, vec![found("a.rs", 9), found("b.rs", 2)]);
    assert_eq!(
        state.rows,
        [
            Row::File { first: 0, count: 3 },
            Row::Match(0),
            Row::Match(1),
            Row::Match(2),
            Row::File { first: 3, count: 1 },
            Row::Match(3),
        ]
    );
    assert_eq!(state.files, 2);

    // A batch from a search that was replaced changes nothing.
    state.add(current - 1, vec![found("old.rs", 1)]);
    assert_eq!(state.results.len(), 4);
    state.finish(current - 1, Err(anyhow::anyhow!("late")), Duration::ZERO);
    assert!(matches!(state.progress, Progress::Idle));

    let summary = Summary {
        matches: 4,
        more: false,
        cancelled: false,
    };
    state.finish(current, Ok(summary), Duration::from_millis(12));
    assert_eq!(
        state.summary_line().unwrap(),
        "4 results in 2 files · 12 ms"
    );
}

#[test]
fn starting_a_new_search_while_one_runs_keeps_only_the_replacement() {
    let dir = tempfile::tempdir().unwrap();
    for idx in 0..300 {
        std::fs::write(
            dir.path().join(format!("a_{idx}.txt")),
            format!("alpha_needle {idx}\n"),
        )
        .unwrap();
    }
    for idx in 0..2 {
        std::fs::write(
            dir.path().join(format!("b_{idx}.txt")),
            format!("beta_needle {idx}\n"),
        )
        .unwrap();
    }

    let (tx, rx) = std::sync::mpsc::channel();
    let ctx = tiny_ui::typeface::test_context();
    let mut state = SearchState::default();
    state.query.text = "alpha_needle".to_owned();
    state.start(dir.path(), &tx, &ctx);
    state.query.text = "beta_needle".to_owned();
    state.start(dir.path(), &tx, &ctx);

    let mut done_count = 0;
    while done_count < 2 {
        match rx.recv_timeout(Duration::from_secs(10)).unwrap() {
            crate::app::Msg::SearchBatch(generation, batch) => state.add(generation, batch),
            crate::app::Msg::SearchDone {
                generation,
                result,
                took,
            } => {
                state.finish(generation, result, took);
                done_count += 1;
            }
            _ => {}
        }
    }
    assert_eq!(state.match_count(), 2);
    assert!(state.results.iter().all(|m| m.text.contains("beta_needle")));
}

#[test]
fn external_runs_keep_filter_source_separate_and_resolve_excerpt_paths() {
    let mut state = SearchState::default();
    state.query.text = " needle ".to_owned();
    state.include_files = "*.rs".to_owned();
    state.exclude_files = "generated/**".to_owned();
    let expected = state.effective_query();
    state.prepare_external_run();
    let (generation, _) = state.prepare_external_run();
    assert_eq!(state.effective_query(), expected);
    assert!(state.query.exclude_globs.is_empty());
    state.add(generation, vec![found("secondary/file.rs", 1)]);
    let resolved = std::cell::Cell::new(false);
    let rows = state.excerpts(|path| {
        assert_eq!(path, std::path::Path::new("secondary/file.rs"));
        resolved.set(true);
        "/actual/secondary/file.rs".into()
    });
    assert!(resolved.get());
    assert_eq!(rows.len(), 1);
}
