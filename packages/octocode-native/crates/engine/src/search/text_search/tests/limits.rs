//! PCRE2 worker slots, and cancellation.

use super::*;

#[test]
fn pcre2_worker_slots_are_bounded_and_released() {
    // The worker-slot bound rejects new acquisitions once saturated and
    // frees a slot on release — tested directly on the counter logic.
    use std::sync::atomic::AtomicUsize;
    let counter = AtomicUsize::new(0);
    let max = 3;
    assert!(try_acquire_worker_slot(&counter, max));
    assert!(try_acquire_worker_slot(&counter, max));
    assert!(try_acquire_worker_slot(&counter, max));
    // Saturated: the 4th acquisition is rejected and the counter is unchanged.
    assert!(!try_acquire_worker_slot(&counter, max));
    assert_eq!(counter.load(Ordering::Relaxed), 3);
    // Releasing frees exactly one slot.
    release_worker_slot(&counter);
    assert_eq!(counter.load(Ordering::Relaxed), 2);
    assert!(try_acquire_worker_slot(&counter, max));
    assert!(!try_acquire_worker_slot(&counter, max));
}

#[test]
fn cancellation_stops_the_walk_mid_tree() {
    let t = TmpDir::new();
    for i in 0..60 {
        t.write(&format!("f{i:02}.txt"), "needle\n");
    }
    let mut o = opts(t.path(), "needle");
    o.sort = SearchSort::Traversal;
    let polls = AtomicU32::new(0);
    let cancel = || polls.fetch_add(1, Ordering::SeqCst) >= 6;
    let r = search_cancellable(o, Arc::new(AllowAll), &cancel).expect("ok");
    let searched = r.stats.files_searched.unwrap_or(0);
    assert!(searched <= 6, "walk kept going after cancel: {searched}");
    assert!(
        r.stats.cap_reasons.contains(&CapReason::Cancelled),
        "{:?}",
        r.stats
    );
    assert_eq!(r.stats.capped, Some(true));
}

/// However far a cancel lets a search get, its result is either whole or says
/// it was cancelled: a cancel first seen inside a file (its read, its matched
/// lines) is reported like one seen between walk entries. The root is one
/// file, searched on the calling thread, so the cancel is first seen at the
/// same point on every run, and every point the search looks at it is tried.
#[test]
fn a_cancel_seen_anywhere_in_the_search_is_reported() {
    let t = TmpDir::new();
    let file = t.write("hits.txt", "needle\n".repeat(300));
    let root = file.to_string_lossy().into_owned();
    let search = |cancel_at: u32| {
        let mut o = opts(root.clone(), "needle");
        o.sort = SearchSort::Traversal;
        let polls = AtomicU32::new(0);
        let cancel = || polls.fetch_add(1, Ordering::SeqCst) >= cancel_at;
        let result = search_cancellable(o, Arc::new(AllowAll), &cancel).expect("search");
        (result.stats, polls.load(Ordering::SeqCst))
    };
    let (whole, polls) = search(u32::MAX);
    assert!(!whole.cap_reasons.contains(&CapReason::Cancelled));
    assert!(
        polls > 1,
        "the search looks at the cancel inside the file too"
    );
    for cancel_at in 0..polls {
        let (cut, _) = search(cancel_at);
        let reported = cut.cap_reasons.contains(&CapReason::Cancelled);
        assert!(
            reported
                || (cut.match_count, cut.matched_lines, cut.files_searched)
                    == (whole.match_count, whole.matched_lines, whole.files_searched),
            "cancelled from poll {cancel_at} of {polls}: neither whole nor reported cancelled: {cut:?}"
        );
        assert!(!reported || cut.capped == Some(true), "{cut:?}");
    }
}

#[test]
fn pcre2_extra_worker_slots_respect_global_bound_and_release() {
    use crate::search::text_search::pcre2::{release_worker_slots, try_acquire_extra_worker_slots};
    use std::sync::atomic::AtomicUsize;
    let counter = AtomicUsize::new(0);
    let got = try_acquire_extra_worker_slots(&counter, 6, 4);
    assert_eq!(got, 4);
    assert_eq!(try_acquire_extra_worker_slots(&counter, 2, 4), 0);
    release_worker_slots(&counter, 2);
    assert_eq!(counter.load(Ordering::Relaxed), 2);
    assert_eq!(try_acquire_extra_worker_slots(&counter, 5, 4), 2);
    release_worker_slots(&counter, 4);
    assert_eq!(counter.load(Ordering::Relaxed), 0);
}

#[test]
fn multiline_test_code_filters_each_line_group_independently_across_cfg_test_boundary() {
    use crate::types::TestCodeScope;

    let t = TmpDir::new();
    let content = "\
fn prod() {
    let alpha = 1;
    let beta = 2;
}

#[cfg(test)]
mod tests {
    fn test_fn() {
        let alpha = 1;
        let beta = 2;
    }
}
";
    t.write("mixed.rs", content);

    let scope = |keep_test: bool| {
        Some(TestCodeScope {
            keep_test,
            test_path: Arc::new(|_| false),
            unread_test_path: Arc::new(|_| false),
            may_hold: Arc::new(|_| true),
            spans: Arc::new(|_| Arc::new(vec![[6, 12]])),
        })
    };

    let run = |keep_test: bool| {
        let mut o = opts(t.path(), r"alpha = 1;\n\s*let beta = 2;");
        o.multiline = Some(true);
        o.test_code = scope(keep_test);
        search(o).expect("multiline search")
    };

    let excluded = run(false);
    assert_eq!(excluded.files.len(), 1);
    assert_eq!(excluded.files[0].matches.len(), 1);
    assert_eq!(excluded.files[0].matches[0].first_line, 2);

    let only = run(true);
    assert_eq!(only.files.len(), 1);
    assert_eq!(only.files[0].matches.len(), 1);
    assert_eq!(only.files[0].matches[0].first_line, 9);
}

#[test]
fn held_whole_pre_nul_prefix_honors_test_code_filtering() {
    use crate::types::TestCodeScope;

    let t = TmpDir::new();
    let mut bytes = b"\
fn prod() {
    let needle = 1;
}

#[cfg(test)]
mod tests {
    fn in_test() {
        let needle = 2;
    }
}
"
    .to_vec();
    // Place the NUL past SNIFF_BYTES so the file passes text sniff and hits
    // the pre-NUL prefix path (`binaryQuit`) rather than whole-file binary skip.
    while bytes.len() <= crate::text::SNIFF_BYTES + 64 {
        bytes.extend_from_slice(b"// filler line before binary tail\n");
    }
    bytes.extend_from_slice(b"\0\x01\x02trailing binary");
    let path = Path::new(&t.path()).join("prefixed.rs");
    fs::write(&path, &bytes).expect("write");

    let scope = |keep_test: bool| {
        Some(TestCodeScope {
            keep_test,
            test_path: Arc::new(|_| false),
            unread_test_path: Arc::new(|_| false),
            may_hold: Arc::new(|_| true),
            spans: Arc::new(|_| Arc::new(vec![[5, 10]])),
        })
    };

    let mut o = opts(t.path(), "needle");
    o.test_code = scope(false);
    let excluded = search(o).expect("search");
    assert_eq!(excluded.files.len(), 1);
    assert_eq!(
        excluded.files[0]
            .matches
            .iter()
            .map(|m| m.line)
            .collect::<Vec<_>>(),
        vec![2],
        "held_whole pre-NUL prefix must exclude #[cfg(test)] hits"
    );

    let mut o_only = opts(t.path(), "needle");
    o_only.test_code = scope(true);
    let only = search(o_only).expect("search");
    assert_eq!(only.files.len(), 1);
    assert_eq!(
        only.files[0]
            .matches
            .iter()
            .map(|m| m.line)
            .collect::<Vec<_>>(),
        vec![8],
        "held_whole pre-NUL prefix must keep #[cfg(test)] hits under TestCode::Only"
    );
}
