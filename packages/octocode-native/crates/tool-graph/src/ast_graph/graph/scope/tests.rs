use super::*;

#[test]
fn suggestions_descend_through_a_directory_holding_nearly_every_file() {
    let files = [
        "packages/native/a.rs",
        "packages/native/b.rs",
        "packages/native/c.rs",
        "packages/web/a.ts",
        "packages/web/b.ts",
        "packages/cli/a.ts",
        "packages/x.ts",
        "README.md",
    ];
    assert_eq!(
        narrower_scopes(files),
        [
            ("packages/native".to_owned(), 3),
            ("packages/web".to_owned(), 2),
            ("packages/cli".to_owned(), 1),
        ]
    );
}

#[test]
fn suggestions_stop_at_the_level_where_files_divide() {
    let files = ["a/1.ts", "a/2.ts", "b/1.ts", "b/2.ts", "c/1.ts", "top.ts"];
    assert_eq!(
        narrower_scopes(files),
        [
            ("a".to_owned(), 2),
            ("b".to_owned(), 2),
            ("c".to_owned(), 1)
        ]
    );
}

#[test]
fn a_flat_tree_has_no_narrower_directory() {
    assert!(narrower_scopes(["a.ts", "b.ts"]).is_empty());
    let hints = narrower_scope_hints(Path::new("/w"), &BuildScope::default(), ["a.ts"]);
    assert_eq!(hints.len(), 1, "{hints:?}");
    assert!(hints[0].contains("exclude "), "{hints:?}");
}

#[test]
fn narrower_scope_hints_join_the_hints_an_error_already_carries() {
    let files = ["a/1.ts", "a/2.ts", "b/1.ts"];
    let mut row = serde_json::json!({
        "errorCode": octocode_contract_types::ErrorCode::ScopeTooBroad,
        "hints": ["earlier hint"],
    });
    let scope = BuildScope::default();
    hint_narrower_scopes(&mut row, Path::new("/w"), &scope, files);
    hint_narrower_scopes(&mut row, Path::new("/w"), &scope, files);
    let hints = row["hints"].as_array().expect("hints");
    let texts = hints.iter().filter_map(|h| h.as_str()).collect::<Vec<_>>();
    assert_eq!(texts[0], "earlier hint", "{texts:?}");
    for hint in narrower_scope_hints(Path::new("/w"), &scope, files) {
        assert_eq!(
            texts.iter().filter(|text| **text == hint).count(),
            1,
            "{hint}: {texts:?}"
        );
    }
}

#[test]
fn parallel_admission_reserves_without_false_refusal_and_shrinks_headroom_on_take_charge() {
    use octocode_engine::memory::ProcessMemoryEnvelope;
    use octocode_io::memo::MemoryBudget;
    use octocode_tools_shared::page_memo::PageMemo;
    use std::sync::{Arc, Barrier};

    static BUDGET: MemoryBudget = MemoryBudget::new(|| 512 * 1024);
    static ENVELOPE: ProcessMemoryEnvelope = ProcessMemoryEnvelope::new(|| 512 * 1024, &BUDGET);

    // Fill the backing budget with idle retained entries so Admission::admit()
    // must trigger `evict_to_fit()` outside its mutex.
    let memo: PageMemo<Vec<u8>> = PageMemo::with_budget(&BUDGET);
    for idx in 0..8 {
        memo.put(
            format!("idle-{idx}"),
            "policy".into(),
            48 * 1024,
            vec![0u8; 48 * 1024],
        );
    }
    assert!(BUDGET.used() >= 300 * 1024);

    let scan = super::super::GraphScan {
        limits: Limits::for_memory(512 * 1024, 512 * 1024),
        ..Default::default()
    };
    let entries = (0..64)
        .map(|idx| octocode_engine::types::FileSystemEntry {
            path: format!("/w/src/f{idx}.ts"),
            relative_path: format!("src/f{idx}.ts"),
            name: format!("f{idx}.ts"),
            entry_type: octocode_engine::types::FileKind::File,
            size: Some(4096),
            modified_time: None,
            walk_position: idx,
            stamp: None,
        })
        .collect::<Vec<_>>();
    let admission = Admission::with_envelope(&scan, Path::new("/w"), &entries, &ENVELOPE);
    let gate = Arc::new(Barrier::new(8));

    // 8 workers × 8 files × 6 KiB = 384 KiB (fits inside 512 KiB envelope once idle entries evict).
    std::thread::scope(|scope| {
        let mut handles = Vec::new();
        for _ in 0..8 {
            let admission = &admission;
            let gate = Arc::clone(&gate);
            handles.push(scope.spawn(move || {
                gate.wait();
                for _ in 0..8 {
                    admission
                        .admit(1, 6 * 1024)
                        .expect("concurrent admit within envelope must succeed");
                }
            }));
        }
        for handle in handles {
            handle.join().expect("worker joined");
        }
    });

    let expected_bytes = 64 * 6 * 1024;
    assert_eq!(
        admission.tally(),
        Tally {
            nodes: 128,
            edges: 64
        }
    );
    let charge = admission.take_charge();
    assert_eq!(
        ENVELOPE.active_bytes(),
        expected_bytes,
        "take_charge must shrink unused batch headroom to exact charged bytes"
    );
    assert!(
        ENVELOPE.active_bytes() + BUDGET.used() <= ENVELOPE.limit(),
        "idle caches must have been evicted to stay within envelope"
    );
    charge.release();
    assert_eq!(ENVELOPE.active_bytes(), 0);
}

#[test]
fn admission_refuses_when_envelope_is_exhausted() {
    use octocode_engine::memory::ProcessMemoryEnvelope;
    use octocode_io::memo::MemoryBudget;

    static BUDGET: MemoryBudget = MemoryBudget::new(|| 64 * 1024);
    static ENVELOPE: ProcessMemoryEnvelope = ProcessMemoryEnvelope::new(|| 64 * 1024, &BUDGET);

    let pinned = ENVELOPE
        .try_reserve(56 * 1024)
        .expect("reserve most of envelope");
    let scan = super::super::GraphScan {
        limits: Limits::for_memory(64 * 1024, 64 * 1024),
        ..Default::default()
    };
    let entries = [octocode_engine::types::FileSystemEntry {
        path: "/w/src/a.ts".into(),
        relative_path: "src/a.ts".into(),
        name: "a.ts".into(),
        entry_type: octocode_engine::types::FileKind::File,
        size: Some(16 * 1024),
        modified_time: None,
        walk_position: 1,
        stamp: None,
    }];
    let admission = Admission::with_envelope(&scan, Path::new("/w"), &entries, &ENVELOPE);
    let err = admission
        .admit(1, 16 * 1024)
        .expect_err("must refuse past envelope");
    assert_eq!(err.code, ErrorCode::ScopeTooBroad);
    let second = admission
        .admit(1, 1024)
        .expect_err("subsequent calls receive the first refusal");
    assert_eq!(second.message, err.message);
    drop(pinned);
    assert_eq!(ENVELOPE.active_bytes(), 0);
}

/// Exercises the exact concurrent refill-exhaustion race: the envelope equals
/// the exact build total (< `PROCESS_CHARGE_CHUNK`), so Worker 1's chunk refill
/// temporarily consumes 100% of the envelope while sibling workers fail their
/// direct `reserve_from(bytes)` call. Even when Worker 1 finishes and clears
/// `refilling` before siblings re-lock `self.charged`, `refill_epoch` and the
/// headroom re-check guarantee zero false `ScopeTooBroad` refusals.
#[test]
fn concurrent_refill_exhaustion_never_triggers_false_scope_too_broad() {
    use octocode_engine::memory::ProcessMemoryEnvelope;
    use octocode_io::memo::MemoryBudget;
    use std::sync::{Arc, Barrier};

    static BUDGET: MemoryBudget = MemoryBudget::new(|| 160 * 1024);
    static ENVELOPE: ProcessMemoryEnvelope = ProcessMemoryEnvelope::new(|| 160 * 1024, &BUDGET);

    let scan = super::super::GraphScan {
        limits: Limits::for_memory(256 * 1024, 160 * 1024),
        ..Default::default()
    };
    let entries = (0..160)
        .map(|idx| octocode_engine::types::FileSystemEntry {
            path: format!("/w/src/r{idx}.ts"),
            relative_path: format!("src/r{idx}.ts"),
            name: format!("r{idx}.ts"),
            entry_type: octocode_engine::types::FileKind::File,
            size: Some(1024),
            modified_time: None,
            walk_position: idx,
            stamp: None,
        })
        .collect::<Vec<_>>();

    for _round in 0..8 {
        let admission = Admission::with_envelope(&scan, Path::new("/w"), &entries, &ENVELOPE);
        let gate = Arc::new(Barrier::new(16));
        std::thread::scope(|scope| {
            let mut handles = Vec::new();
            for _ in 0..16 {
                let admission = &admission;
                let gate = Arc::clone(&gate);
                handles.push(scope.spawn(move || {
                    gate.wait();
                    for _ in 0..10 {
                        admission
                            .admit(1, 1024)
                            .expect("exact-fit concurrent refill must never falsely refuse");
                    }
                }));
            }
            for handle in handles {
                handle.join().expect("worker joined");
            }
        });
        let charge = admission.take_charge();
        assert_eq!(ENVELOPE.active_bytes(), 160 * 1024);
        charge.release();
        assert_eq!(ENVELOPE.active_bytes(), 0);
    }
}
