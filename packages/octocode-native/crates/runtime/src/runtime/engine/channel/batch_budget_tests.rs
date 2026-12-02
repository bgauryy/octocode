use crate::runtime::engine::channel::batch::{BatchCancel, batch_width, run_batch_cancelled};
use octocode_contract_types::ErrorCode;
use octocode_io::cancellation::Cancellation;
use octocode_runtime_base::execution::ExecutionError;
use octocode_runtime_base::id::ToolFamily;
use octocode_runtime_base::response::outcome::DomainResult;
use serde_json::json;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Condvar, Mutex, PoisonError};
use std::time::{Duration, Instant};

use super::*;

/// Read-only rows fan out per query with local tools capped at `host_cores()`;
/// classification stays ordered.
/// How many cores each row's own work takes is the process budget's, not
/// the batch's (`octocode_engine::cpu`).
#[test]
fn independent_batches_fan_out_one_thread_per_query_and_classification_stays_ordered() {
    let cores = octocode_engine::cpu::host_cores();
    let wide = cores * 4 + 2;
    for id in ToolId::ALL {
        let ordered = matches!(id, ToolId::Clasify);
        let expected_five = if ordered {
            1
        } else if id.family() == ToolFamily::Local {
            5.min(cores).max(1)
        } else {
            5
        };
        assert_eq!(batch_width(id, 5), expected_five, "{id}");
        let expected_wide = if ordered {
            1
        } else if id.family() == ToolFamily::Local {
            cores
        } else {
            wide
        };
        assert_eq!(batch_width(id, wide), expected_wide, "{id}");
        assert_eq!(batch_width(id, 1), 1, "{id}");
        assert_eq!(batch_width(id, 0), 1, "{id}");
    }
}

#[test]
fn sixteen_row_batch_never_exceeds_configured_width_in_active_workers() {
    let queries = (0_usize..16).collect::<Vec<_>>();
    let cores_width = batch_width(ToolId::LocalSearch, queries.len());
    for width in [4_usize, cores_width] {
        let cancel = BatchCancel::detached();
        let active = AtomicUsize::new(0);
        let peak = AtomicUsize::new(0);
        let gate = (Mutex::new(0_usize), Condvar::new());

        let rows = run_batch_cancelled(width, &queries, &cancel, |&query| {
            let now_active = active.fetch_add(1, Ordering::SeqCst) + 1;
            peak.fetch_max(now_active, Ordering::SeqCst);
            assert!(
                now_active <= width,
                "active workers {now_active} exceeded width {width}"
            );
            if query < width {
                let (lock, ready) = &gate;
                let mut arrived = lock.lock().unwrap_or_else(PoisonError::into_inner);
                *arrived += 1;
                if *arrived >= width {
                    ready.notify_all();
                } else {
                    let (_guard, _) = ready
                        .wait_timeout_while(arrived, Duration::from_millis(40), |count| {
                            *count < width
                        })
                        .unwrap_or_else(PoisonError::into_inner);
                }
            }
            std::thread::sleep(Duration::from_millis(2));
            active.fetch_sub(1, Ordering::SeqCst);
            Ok(query * 10)
        })
        .expect("16-row bounded batch succeeds");

        assert_eq!(active.load(Ordering::SeqCst), 0);
        assert!(
            peak.load(Ordering::SeqCst) <= width,
            "peak concurrency {} exceeded width {width}",
            peak.load(Ordering::SeqCst)
        );
        if width > 1 {
            assert!(
                peak.load(Ordering::SeqCst) >= 2,
                "expected concurrent execution for width {width}, observed peak {}",
                peak.load(Ordering::SeqCst)
            );
        }
        assert_eq!(
            rows,
            queries.iter().map(|q| q * 10).collect::<Vec<_>>(),
            "query order must be preserved under atomic work stealing"
        );
    }
}

#[test]
fn fatal_execution_error_short_circuits_sibling_rows_and_warm_under_100ms() {
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()
        .expect("tokio runtime");
    let handle = runtime.handle().clone();
    let parent = Cancellation::new();
    let batch_cancel = BatchCancel::new(&parent, Some(&handle));
    let queries = (0_usize..16).collect::<Vec<_>>();
    let width = 4_usize;
    let started = AtomicUsize::new(0);
    let gate = (Mutex::new(0_usize), Condvar::new());

    let started_at = Instant::now();
    let outcome = std::thread::scope(|scope| {
        // Simulate `run_warm` waiting up to 10s unless `batch_cancel` fires.
        let warm_handle = handle.clone();
        let warm_cancel = batch_cancel.cancellation().clone();
        let warm = scope.spawn(move || {
            warm_handle.block_on(async move {
                tokio::select! {
                    () = warm_cancel.cancelled() => true,
                    () = tokio::time::sleep(Duration::from_secs(10)) => false,
                }
            })
        });

        let batch_outcome = run_batch_cancelled(width, &queries, &batch_cancel, |&query| {
            started.fetch_add(1, Ordering::SeqCst);
            if query < width {
                let (lock, ready) = &gate;
                let mut arrived = lock.lock().unwrap_or_else(PoisonError::into_inner);
                *arrived += 1;
                if *arrived >= width {
                    ready.notify_all();
                } else {
                    let (_guard, _) = ready
                        .wait_timeout_while(arrived, Duration::from_millis(40), |count| {
                            *count < width
                        })
                        .unwrap_or_else(PoisonError::into_inner);
                }
            }
            if query == 0 {
                std::thread::sleep(Duration::from_millis(5));
                return Err(ExecutionError::WorkerFailed);
            }
            let row_cancel = batch_cancel.cancellation().clone();
            handle.block_on(async move {
                tokio::select! {
                    () = row_cancel.cancelled() => Err(ExecutionError::Cancelled),
                    () = tokio::time::sleep(Duration::from_secs(10)) => Ok(query),
                }
            })
        });
        let warm_cancelled = warm.join().expect("warm thread joins cleanly");
        assert!(
            warm_cancelled,
            "in-flight warm task must abort on fatal row error"
        );
        batch_outcome
    });

    let elapsed = started_at.elapsed();
    assert_eq!(outcome, Err(ExecutionError::WorkerFailed));
    assert!(
        elapsed < Duration::from_millis(100),
        "fatal error took {elapsed:?} instead of aborting 10s siblings in < 100ms"
    );
    assert!(
        started.load(Ordering::SeqCst) < queries.len(),
        "atomic work-stealing queue must stop claiming unstarted rows after fatal error"
    );
    assert!(
        !parent.is_cancelled(),
        "child BatchCancel must not mutate parent request Cancellation"
    );

    // Parent cancellation must also propagate down to a child `BatchCancel` immediately.
    let parent_for_prop = Cancellation::new();
    let child_for_prop = BatchCancel::new(&parent_for_prop, Some(&handle));
    let prop_started = Instant::now();
    let cancel_parent = parent_for_prop.clone();
    let prop_handle = handle.spawn(async move {
        tokio::time::sleep(Duration::from_millis(5)).await;
        cancel_parent.cancel();
    });
    let prop_outcome = run_batch_cancelled(2, &[0_usize, 1], &child_for_prop, |_| {
        let row_cancel = child_for_prop.cancellation().clone();
        handle.block_on(async move {
            tokio::select! {
                () = row_cancel.cancelled() => Err(ExecutionError::Cancelled),
                () = tokio::time::sleep(Duration::from_secs(10)) => Ok(()),
            }
        })
    });
    runtime.block_on(prop_handle).expect("parent cancel task");
    assert_eq!(prop_outcome, Err(ExecutionError::Cancelled));
    assert!(prop_started.elapsed() < Duration::from_millis(100));
}

#[test]
fn per_row_domain_error_does_not_cancel_siblings_and_preserves_notices() {
    const ROW_KINDS: [&str; 8] = [
        "batch-row-0",
        "batch-row-1",
        "batch-row-2",
        "batch-row-3",
        "batch-row-4",
        "batch-row-5",
        "batch-row-6",
        "batch-row-7",
    ];
    let queries = (0_usize..8).collect::<Vec<_>>();
    let parent = Cancellation::new();
    let batch_cancel = BatchCancel::detached();
    let notice_scope = octocode_io::notice::Scope::default();
    let _entered_scope = notice_scope.enter();
    let result_notes = octocode_io::notice::ResultNotes::default();
    let _entered_notes = result_notes.enter();

    let rows = run_batch_cancelled(4, &queries, &batch_cancel, |&query| {
        if query == 0 {
            octocode_io::notice::raise_in_result(ROW_KINDS[0], "row-0-domain-warning");
            return Ok(DomainResult::failure(
                ErrorCode::NotFound,
                "missing path in row 0",
                vec!["check path".to_owned()],
                None,
            ));
        }
        // Wait past row 0's completion to prove row 0's per-query tool error
        // never cancels `batch_cancel` or disturbs sibling rows.
        std::thread::sleep(Duration::from_millis(10));
        assert!(
            !batch_cancel.is_cancelled(),
            "Ok(DomainResult) tool error must never cancel BatchCancel"
        );
        octocode_io::notice::raise_in_result(ROW_KINDS[query], format!("row-{query}-note"));
        Ok(DomainResult::payload(
            json!({
                "row": query,
                "warnings": [format!("per-row-warning-{query}")],
            }),
            Some("hasResults"),
        ))
    })
    .expect("per-row DomainResult failure is non-fatal to the batch");

    assert!(!batch_cancel.is_cancelled());
    assert!(!parent.is_cancelled());
    assert_eq!(rows.len(), queries.len());
    assert_eq!(rows[0].status, Some("error"));
    assert_eq!(rows[0].data["errorCode"], json!("notFound"));
    for (query, row) in rows.iter().enumerate().skip(1) {
        assert_eq!(row.status, Some("hasResults"));
        assert_eq!(row.data["row"], json!(query));
        assert_eq!(
            row.data["warnings"],
            json!([format!("per-row-warning-{query}")])
        );
    }

    let collected_notes = result_notes.take();
    assert!(collected_notes.iter().any(|n| n == "row-0-domain-warning"));
    for query in 1..queries.len() {
        let expected = format!("row-{query}-note");
        assert!(
            collected_notes.iter().any(|n| n == &expected),
            "missing carried notice {expected}"
        );
    }
}

#[test]
fn outer_batch_condvar_waiters_never_starve_inner_cpu_pool_parallelism() {
    let cores = octocode_engine::cpu::host_cores().max(2);
    let queries = (0..cores).collect::<Vec<_>>();
    let cancel = BatchCancel::detached();
    let waiters_ready = (Mutex::new(0_usize), Condvar::new());
    let leader_done = (Mutex::new(false), Condvar::new());

    let started = Instant::now();
    let rows = run_batch_cancelled(cores, &queries, &cancel, |&query| {
        if query > 0 {
            let (lock, cvar) = &waiters_ready;
            {
                let mut count = lock.lock().unwrap_or_else(PoisonError::into_inner);
                *count += 1;
                cvar.notify_all();
            }
            let (done_lock, done_cvar) = &leader_done;
            let guard = done_lock.lock().unwrap_or_else(PoisonError::into_inner);
            let (_guard, timed_out) = done_cvar
                .wait_timeout_while(guard, Duration::from_secs(5), |done| !*done)
                .unwrap_or_else(PoisonError::into_inner);
            assert!(
                !timed_out.timed_out(),
                "outer condvar waiter starved inner cpu::POOL work"
            );
            return Ok(query);
        }
        // Wait until all `cores - 1` sibling batch workers are parked on `leader_done`.
        {
            let (lock, cvar) = &waiters_ready;
            let guard = lock.lock().unwrap_or_else(PoisonError::into_inner);
            let _ = cvar
                .wait_timeout_while(guard, Duration::from_secs(2), |count| *count < cores - 1)
                .unwrap_or_else(PoisonError::into_inner);
        }
        // Dispatch full-width work onto `cpu::POOL` while `cores - 1` outer
        // batch workers hold condvar waits; this would deadlock if outer batch
        // workers occupied `cpu::POOL` threads.
        let inner_ran = AtomicUsize::new(0);
        octocode_engine::cpu::run_parallel(cores, |_| {
            inner_ran.fetch_add(1, Ordering::Relaxed);
        })
        .expect("inner cpu::POOL run");
        assert!(inner_ran.load(Ordering::Relaxed) >= 1);
        let (done_lock, done_cvar) = &leader_done;
        *done_lock.lock().unwrap_or_else(PoisonError::into_inner) = true;
        done_cvar.notify_all();
        Ok(0)
    })
    .expect("batch completes without cpu::POOL starvation");

    assert_eq!(rows, queries);
    assert!(started.elapsed() < Duration::from_secs(5));
}
