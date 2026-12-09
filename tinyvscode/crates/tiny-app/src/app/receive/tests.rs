use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::channel;

use crate::agent::{Call, Request, Ticket};
use crate::app::{App, Msg};

#[test]
fn receive_scheduled_bounds_floods_requests_repaint_and_serves_both_queues_fairly() {
    let base = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../../.octocode/tmp/tiny-app-tests");
    std::fs::create_dir_all(&base).unwrap();
    let home = tempfile::TempDir::new_in(&base).unwrap();
    let ws1 = tempfile::TempDir::new_in(&base).unwrap();
    let ws2 = tempfile::TempDir::new_in(&base).unwrap();

    let mut app = App::for_test(home.path().to_path_buf(), ws1.path().to_path_buf(), true);
    let parked_tx = app.tx.clone();
    app.switch_workspace(tiny_core::config::WorkspaceSpec::SingleFolder(
        ws2.path().to_path_buf(),
    ));

    // Flood both parked (`ws1`) and active (`ws2`) queues beyond a single pass budget,
    // placing an Agent Context request after the initial slice in each queue.
    for _ in 0..80 {
        parked_tx.send(Msg::Quiet(Ok(()))).unwrap();
        app.tx.send(Msg::Quiet(Ok(()))).unwrap();
    }
    let (parked_ctx_tx, parked_ctx_rx) = channel();
    parked_tx
        .send(Msg::Agent(Request {
            ticket: Ticket::default(),
            call: Call::Context {
                reply: parked_ctx_tx,
            },
        }))
        .unwrap();
    let (active_ctx_tx, active_ctx_rx) = channel();
    app.tx
        .send(Msg::Agent(Request {
            ticket: Ticket::default(),
            call: Call::Context {
                reply: active_ctx_tx,
            },
        }))
        .unwrap();

    let ctx = tiny_ui::typeface::test_context();
    let repainted = Arc::new(AtomicBool::new(false));
    let flag = Arc::clone(&repainted);
    ctx.set_request_repaint_callback(move |_| {
        flag.store(true, Ordering::Relaxed);
    });

    // Pass 1 must cap at its budget and request a repaint wakeup.
    assert!(app.receive_scheduled(&ctx));
    assert!(repainted.load(Ordering::Relaxed));

    // Subsequent scheduled passes drain both queues fairly without starving either agent call.
    for _ in 0..8 {
        if !app.receive_scheduled(&ctx) {
            break;
        }
    }
    assert_eq!(parked_ctx_rx.try_recv().unwrap()["warm"], true);
    assert!(active_ctx_rx.try_recv().is_ok());
    assert!(!app.receive_scheduled(&ctx));
}
