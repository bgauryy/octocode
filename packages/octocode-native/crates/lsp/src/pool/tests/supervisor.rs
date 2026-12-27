use super::*;

/// V5: Cancelling/dropping the leader caller of a deduplicated start MUST NOT
/// abort the startup for remaining uncancelled waiters.
#[tokio::test]
async fn cancelling_leader_keeps_startup_alive_for_remaining_waiter() {
    let pool = Arc::new(pool(4, 60_000));
    let starts = Arc::new(AtomicUsize::new(0));
    let started_notify = Arc::new(tokio::sync::Notify::new());
    let (tx, rx) = oneshot::channel::<()>();
    let rx = Arc::new(Mutex::new(Some(rx)));

    let leader = {
        let pool = Arc::clone(&pool);
        let starts = Arc::clone(&starts);
        let started_notify = Arc::clone(&started_notify);
        let rx = Arc::clone(&rx);
        tokio::spawn(async move {
            pool.acquire("k".into(), "k".into(), move || async move {
                starts.fetch_add(1, Ordering::SeqCst);
                started_notify.notify_one();
                if let Some(rx) = rx.lock().await.take() {
                    let _ = rx.await;
                }
                Ok(Some(FakeClient::new(42)))
            })
            .await
        })
    };

    // Wait until the supervisor task actually enters the start closure.
    started_notify.notified().await;

    // Second waiter joins the same in-flight start.
    let waiter = {
        let pool = Arc::clone(&pool);
        let starts = Arc::clone(&starts);
        tokio::spawn(async move {
            pool.acquire("k".into(), "k".into(), move || async move {
                starts.fetch_add(1, Ordering::SeqCst);
                Ok(Some(FakeClient::new(99)))
            })
            .await
        })
    };

    // Give waiter a chance to register on the in-flight entry.
    for _ in 0..8 {
        tokio::task::yield_now().await;
    }

    // Cancel the leader task while waiter is still waiting.
    leader.abort();
    let _ = leader.await;

    // Release the startup future.
    let _ = tx.send(());

    let client = waiter
        .await
        .expect("waiter joined")
        .expect("acquire ok")
        .expect("client installed");
    assert_eq!(client.id, 42, "waiter receives the leader's started client");
    assert_eq!(
        starts.load(Ordering::SeqCst),
        1,
        "only one server start ran"
    );
}

/// V5: When ALL waiters are explicitly cancelled (0 remaining waiters and no
/// deadline keep-warming), the in-flight supervisor aborts cleanly and clears
/// the slot.
#[tokio::test]
async fn cancelling_all_waiters_aborts_in_flight_start() {
    let pool = Arc::new(pool(4, 60_000));
    let started_notify = Arc::new(tokio::sync::Notify::new());
    let dropped_flag = Arc::new(AtomicBool::new(false));
    let dropped_notify = Arc::new(tokio::sync::Notify::new());

    struct DropFlag(Arc<AtomicBool>, Arc<tokio::sync::Notify>);
    impl Drop for DropFlag {
        fn drop(&mut self) {
            self.0.store(true, Ordering::SeqCst);
            self.1.notify_one();
        }
    }

    let leader = {
        let pool = Arc::clone(&pool);
        let started_notify = Arc::clone(&started_notify);
        let dropped_flag = Arc::clone(&dropped_flag);
        let dropped_notify = Arc::clone(&dropped_notify);
        tokio::spawn(async move {
            pool.acquire("k".into(), "k".into(), move || async move {
                let _guard = DropFlag(dropped_flag, dropped_notify);
                started_notify.notify_one();
                std::future::pending::<SharedResult<FakeClient>>().await
            })
            .await
        })
    };

    started_notify.notified().await;
    leader.abort();
    let _ = leader.await;

    // Supervisor must notice 0 waiters and drop the pending startup future.
    tokio::time::timeout(Duration::from_secs(2), dropped_notify.notified())
        .await
        .expect("startup future aborted when last waiter dropped");
    assert!(dropped_flag.load(Ordering::SeqCst));
}
