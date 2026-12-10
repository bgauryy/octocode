use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use super::{Jobs, LspJob};
use crate::lsp::{Ask, Request};

fn sync(path: &Path, text: &str, saved: bool) -> LspJob {
    LspJob::Sync {
        path: path.to_owned(),
        text: text.into(),
        saved,
    }
}

fn ask(path: &Path, seq: u64, text: &str, ask: Ask) -> LspJob {
    LspJob::Ask {
        path: path.to_owned(),
        request: Request {
            seq,
            text: text.into(),
            resolved: None,
            ask,
        },
    }
}

/// Everything waiting, in order, without blocking.
fn drain(jobs: &Jobs) -> Vec<LspJob> {
    jobs.take_all()
}

#[test]
fn a_save_stays_at_the_saved_revision_and_the_newer_edit_follows_unsaved() {
    let (a, b) = (PathBuf::from("a.rs"), PathBuf::from("b.rs"));
    let jobs = Jobs::default();
    jobs.push(sync(&a, "v1", false));
    jobs.push(sync(&a, "v2", true));
    jobs.push(sync(&a, "v3", false));
    jobs.push(sync(&a, "v4", false));
    jobs.push(LspJob::Close(a.clone()));
    jobs.push(sync(&b, "b1", false));
    assert_eq!(
        drain(&jobs),
        vec![
            sync(&a, "v2", true),
            LspJob::Close(a.clone()),
            sync(&b, "b1", false)
        ]
    );

    // Without the close: change v2, save v2, then v4 as a dirty change.
    let jobs = Jobs::default();
    for (text, saved) in [("v1", false), ("v2", true), ("v3", false), ("v4", false)] {
        jobs.push(sync(&a, text, saved));
    }
    assert_eq!(
        drain(&jobs),
        vec![sync(&a, "v2", true), sync(&a, "v4", false)]
    );

    // Two saves in a row: the server sees the last one saved.
    let jobs = Jobs::default();
    jobs.push(sync(&a, "v1", true));
    jobs.push(sync(&a, "v2", true));
    assert_eq!(drain(&jobs), vec![sync(&a, "v2", true)]);
}

#[test]
fn a_slow_server_holds_a_bounded_number_of_snapshots_per_file() {
    let (a, b) = (PathBuf::from("a.rs"), PathBuf::from("b.rs"));
    let text = "x".repeat(10_000);
    let jobs = Jobs::default();
    // A long burst of edits, questions and saves while the worker takes nothing.
    for round in 0..1_000u64 {
        jobs.push(sync(&a, &text, round % 7 == 0));
        jobs.push(ask(&a, round, &text, Ask::Hover { at: 1 }));
        jobs.push(ask(
            &a,
            round,
            &text,
            Ask::Completion {
                at: 1,
                trigger: None,
            },
        ));
        jobs.push(ask(&a, round, &text, Ask::GoTo { at: 1 }));
        jobs.push(sync(&b, &text, false));
    }
    // Every kind of question once, a few syncs between them, and b's latest text.
    assert!(
        jobs.bytes() <= 12 * text.len(),
        "{} bytes queued",
        jobs.bytes()
    );
    let waiting = drain(&jobs);
    let newest = |wanted: fn(&Ask) -> bool| {
        waiting
            .iter()
            .filter_map(|job| match job {
                LspJob::Ask { request, .. } if wanted(&request.ask) => Some(request.seq),
                _ => None,
            })
            .collect::<Vec<_>>()
    };
    assert_eq!(newest(|ask| matches!(ask, Ask::Hover { .. })), vec![999]);
    assert_eq!(newest(|ask| matches!(ask, Ask::GoTo { .. })), vec![999]);
    assert_eq!(
        waiting.iter().filter(|job| job.path() == b).count(),
        1,
        "b keeps getting its latest text"
    );
}

#[test]
fn a_close_drops_what_the_file_still_waited_for() {
    let a = PathBuf::from("a.rs");
    let jobs = Jobs::default();
    jobs.push(sync(&a, "v1", false));
    jobs.push(ask(&a, 1, "v1", Ask::Hover { at: 0 }));
    jobs.push(sync(&a, "v2", true));
    jobs.push(ask(
        &a,
        2,
        "v2",
        Ask::Signature {
            at: 0,
            trigger: None,
        },
    ));
    jobs.push(LspJob::Close(a.clone()));
    assert_eq!(
        drain(&jobs),
        vec![sync(&a, "v2", true), LspJob::Close(a.clone())]
    );
}

#[test]
fn closing_the_queue_wakes_a_waiting_worker() {
    let jobs = Jobs::default();
    let worker = {
        let jobs = jobs.clone();
        std::thread::spawn(move || jobs.pop())
    };
    std::thread::sleep(Duration::from_millis(20));
    let started = Instant::now();
    jobs.close();
    assert_eq!(worker.join().unwrap(), None);
    assert!(started.elapsed() < Duration::from_secs(5));
    // A closed queue takes nothing more.
    jobs.push(LspJob::Close(PathBuf::from("a.rs")));
    assert_eq!(jobs.bytes(), 0);
    assert_eq!(jobs.pop(), None);
}

#[test]
fn revision_checkpoints_do_not_retain_superseded_document_snapshots() {
    let jobs = Jobs::default();
    let path = Path::new("checkpoint.rs");
    for revision in 0..1000 {
        jobs.push(sync(path, "latest", false));
        jobs.push(LspJob::Revision {
            path: path.to_owned(),
            revision,
        });
    }
    assert_eq!(jobs.bytes(), "latest".len());
    let queued = jobs.take_all();
    assert_eq!(queued.len(), 2);
    assert!(matches!(
        queued.last(),
        Some(LspJob::Revision { revision: 999, .. })
    ));
}
