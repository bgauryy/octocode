use super::run_batch;
use octocode_runtime_base::execution::ExecutionError;

#[test]
fn rows_come_back_in_query_order_at_any_width() {
    for width in [1, 3] {
        let rows = run_batch(width, &[1, 2, 3], |query| Ok(query * 10)).expect("batch");
        assert_eq!(rows, [10, 20, 30], "width {width}");
    }
}

#[test]
fn a_failed_row_fails_the_batch() {
    for width in [1, 2] {
        let failed = run_batch(width, &[1, 2], |query| {
            if *query == 2 {
                Err(ExecutionError::WorkerFailed)
            } else {
                Ok(*query)
            }
        });
        assert!(
            matches!(failed, Err(ExecutionError::WorkerFailed)),
            "width {width}"
        );
    }
}

#[test]
fn fast_batch_workers_release_computing_share_before_straggler_finishes() {
    use std::sync::Barrier;
    use std::sync::atomic::{AtomicBool, Ordering};

    let fast_done = AtomicBool::new(false);
    let barrier = Barrier::new(2);
    let rows = run_batch(2, &[0usize, 1usize], |&query| {
        if query == 0 {
            barrier.wait();
            fast_done.store(true, Ordering::SeqCst);
            Ok(0)
        } else {
            barrier.wait();
            while !fast_done.load(Ordering::SeqCst) {
                std::thread::yield_now();
            }
            Ok(1)
        }
    })
    .expect("batch");
    assert_eq!(rows, [0, 1]);
}
