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

#[cfg(unix)]
#[test]
fn parked_cli_drains_beyond_channel_capacity_without_activation() {
    use std::os::unix::fs::PermissionsExt;
    use tiny_core::agent::cli::headless::{self, Provider};
    let base = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../../.octocode/tmp/workspace-resume-tests");
    std::fs::create_dir_all(&base).unwrap();
    let fixture = tempfile::TempDir::new_in(base).unwrap();
    let first = fixture.path().join("first");
    let second = fixture.path().join("second");
    std::fs::create_dir_all(&first).unwrap();
    std::fs::create_dir_all(&second).unwrap();
    for root in [&first, &second] {
        assert!(
            std::process::Command::new("git")
                .args(["init", "-q"])
                .arg(root)
                .status()
                .unwrap()
                .success()
        );
    }
    let program = fixture.path().join("provider");
    std::fs::write(
        &program,
        "#!/bin/sh\ni=0\nwhile [ $i -lt 200 ]; do echo event-$i >&2; i=$((i+1)); done\n",
    )
    .unwrap();
    std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o700)).unwrap();
    let mut app = App::for_test(fixture.path().join("home"), first.clone(), true);
    let run = headless::start(
        headless::Request {
            provider: Provider::Claude,
            program,
            root: first.clone(),
            prompt: "test".into(),
            session: None,
            extra_args: vec![],
            env: vec![],
            launcher: std::env::current_exe().unwrap(),
            socket: None,
            home: fixture.path().join("home"),
            servers: vec![],
            access: tiny_core::config::CliAccess::Own,
            auth: tiny_core::config::CliAuth::Subscription,
            key_ref: None,
        },
        Arc::new(|| {}),
    )
    .unwrap();
    app.agent.cli_chat.active_mut().begin("test".into(), run);
    app.switch_workspace(tiny_core::config::WorkspaceSpec::SingleFolder(
        second.clone(),
    ));
    assert!(
        app.parked_workspaces[0].is_pinned_warm(),
        "a running CLI owns its workspace"
    );
    let ctx = tiny_ui::typeface::test_context();
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    while app.parked_workspaces[0].agent.cli_chat.active().running() {
        assert!(std::time::Instant::now() < deadline, "parked CLI stalled");
        app.receive_scheduled(&ctx);
        std::thread::yield_now();
    }
    let turn = &app.parked_workspaces[0].agent.cli_chat.active().turns[0];
    assert_eq!(turn.details.lines().count(), 200);
    assert_eq!(turn.outcome, crate::agent::cli_chat::Outcome::Done);
    assert_eq!(app.root, second.canonicalize().unwrap());
    assert!(!app.parked_workspaces[0].is_pinned_warm());
}
