use eframe::egui;
use tiny_agent::acp::{AcpCapabilities, AcpEvent, PermissionOption, ToolUpdate};
use tiny_agent::event::{AgentEvent, Outcome};

use super::acp::ChatEntry;
use super::{Call, Request, Ticket};
use crate::app::App;

#[test]
fn a_request_is_either_taken_or_given_up_never_both() {
    let taken = Ticket::default();
    assert!(taken.take());
    assert!(
        !taken.abandon(),
        "the UI thread took it: the connection waits for the answer"
    );
    assert!(!taken.take());

    let given_up = Ticket::default();
    assert!(given_up.abandon());
    assert!(!given_up.take(), "a request given up is never carried out");
}

fn populated_acp_app(home: &std::path::Path, ws: &std::path::Path) -> App {
    std::fs::write(ws.join("src_a.rs"), "fn main() {}\n").unwrap();
    let mut app = App::for_test(home.to_path_buf(), ws.to_path_buf(), true);
    app.config.agent.mcp = false;
    app.config.agent.protocol = tiny_config::AgentProtocol::Acp;

    let mcp_ev = AgentEvent::now("mcp.1", "claude-code", "edit", Outcome::Ok(String::new()))
        .with_target("src_a.rs", Some(1), true);
    super::handle(
        &mut app,
        Request {
            ticket: Ticket::default(),
            call: Call::Record(mcp_ev),
        },
    );
    app.on_acp_event(AcpEvent::Initialized(AcpCapabilities {
        agent_name: "cursor-agent".to_owned(),
        agent_version: Some("1.0".to_owned()),
        can_load_session: true,
        can_list_sessions: true,
    }));
    app.on_acp_event(AcpEvent::SessionReady {
        session_id: "sess-42".to_owned(),
    });
    for chunk in ["Checking ", "file."] {
        app.on_acp_event(AcpEvent::ThoughtChunk {
            session_id: "sess-42".to_owned(),
            text: chunk.to_owned(),
        });
    }
    for chunk in ["Updated ", "`src_a.rs`."] {
        app.on_acp_event(AcpEvent::AgentChunk {
            session_id: "sess-42".to_owned(),
            text: chunk.to_owned(),
        });
    }
    app.on_acp_event(AcpEvent::ToolCall {
        session_id: "sess-42".to_owned(),
        update: ToolUpdate {
            id: "tc-1".to_owned(),
            title: "Edit file".to_owned(),
            outcome: Outcome::Running,
            locations: vec![("src_a.rs".to_owned(), Some(1))],
            has_diff: true,
        },
    });
    app.on_acp_event(AcpEvent::ToolCall {
        session_id: "sess-42".to_owned(),
        update: ToolUpdate {
            id: "tc-1".to_owned(),
            title: "Edit file".to_owned(),
            outcome: Outcome::Ok("done".to_owned()),
            locations: Vec::new(),
            has_diff: false,
        },
    });
    app.on_acp_event(AcpEvent::PermissionRequest {
        request_id: 9,
        session_id: "sess-42".to_owned(),
        title: "Allow write?".to_owned(),
        options: vec![PermissionOption {
            option_id: "allow".to_owned(),
            name: "Allow once".to_owned(),
            kind: "allow_once".to_owned(),
        }],
    });
    app.on_acp_event(AcpEvent::TurnFinished {
        session_id: "sess-42".to_owned(),
        stop_reason: "end_turn".to_owned(),
    });
    app
}

#[test]
fn acp_chunks_coalesce_and_tool_calls_feed_both_chat_and_activity_panel() {
    let home = tempfile::TempDir::new().unwrap();
    let ws = tempfile::TempDir::new().unwrap();
    let mut app = populated_acp_app(home.path(), ws.path());

    assert_eq!(app.agent.acp.session_id.as_deref(), Some("sess-42"));
    assert_eq!(app.agent.acp.entries.len(), 4);
    assert!(matches!(
        &app.agent.acp.entries[0],
        ChatEntry::Thought { text, .. } if text == "Checking file."
    ));
    assert!(matches!(
        &app.agent.acp.entries[1],
        ChatEntry::Agent { text, .. } if text == "Updated `src_a.rs`."
    ));
    assert!(matches!(
        &app.agent.acp.entries[2],
        ChatEntry::Tool(t) if t.locations.len() == 1 && t.has_diff && matches!(t.outcome, Outcome::Ok(_))
    ));
    assert_eq!(app.agent.activity.len(), 2);

    app.show_agent_panel = true;
    app.agent.tab = super::AgentTab::Chat;
    let ctx = crate::look::typeface::test_context();
    let input = egui::RawInput {
        screen_rect: Some(egui::Rect::from_min_size(
            egui::Pos2::ZERO,
            egui::vec2(900.0, 600.0),
        )),
        ..Default::default()
    };
    let mut out = ctx.run_ui(input.clone(), |ui| app.right_panel(ui));
    out.textures_delta.clear();
    assert!(crate::shell::smoke::button_rect(&ctx, "acp-perm:Allow once").is_some());
    assert!(crate::shell::smoke::button_rect(&ctx, "acp-tool:tc-1").is_some());

    app.agent.tab = super::AgentTab::Activity;
    let mut out2 = ctx.run_ui(input, |ui| app.right_panel(ui));
    out2.textures_delta.clear();
    assert!(crate::shell::smoke::button_rect(&ctx, "activity:0").is_some());
}

#[cfg(unix)]
struct LargeSearchHarness {
    _home: tempfile::TempDir,
    _ws: tempfile::TempDir,
    total_files: usize,
    unsaved_asked: std::sync::Arc<std::sync::atomic::AtomicUsize>,
    bridge: super::bridge::Bridge,
    tx: std::sync::mpsc::Sender<crate::app::Msg>,
    ui_pump: std::thread::JoinHandle<()>,
}

#[cfg(unix)]
impl LargeSearchHarness {
    fn new(total_files: usize) -> Self {
        let base = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../../.octocode/tmp/tiny-app-tests");
        std::fs::create_dir_all(&base).expect("tmp");
        let home = tempfile::TempDir::new_in(&base).unwrap();
        let ws = tempfile::TempDir::new_in(&base).unwrap();
        let body = "pub fn compute_step(v: usize) -> usize { v.wrapping_mul(31) }\n".repeat(192);
        for d in 0..60 {
            std::fs::create_dir_all(ws.path().join(format!("crate_{d:02}/src"))).unwrap();
        }
        for i in 0..total_files {
            let file = ws
                .path()
                .join(format!("crate_{:02}/src/mod_{i:04}.rs", i % 60));
            std::fs::write(file, format!("{body}// token_{i}\n")).unwrap();
        }
        let unsaved_asked = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let asked_pump = std::sync::Arc::clone(&unsaved_asked);
        let (tx, rx) = std::sync::mpsc::channel();
        let ui_pump = std::thread::spawn(move || {
            while let Ok(crate::app::Msg::Agent(mut req)) = rx.recv() {
                if req.ticket.take()
                    && let Call::Unsaved { reply } = &mut req.call
                {
                    let _ = reply.send(Vec::new());
                    asked_pump.fetch_add(1, std::sync::atomic::Ordering::Release);
                }
            }
        });
        let roots = std::sync::Arc::new(std::sync::RwLock::new(
            super::roots::WorkspaceRoots::from_single(ws.path(), false).unwrap(),
        ));
        let bridge = super::bridge::Bridge {
            home: home.path().to_path_buf(),
            roots,
            locks: super::locks::FileLocks::default(),
            changesets: super::changeset::ChangesetTracker::default(),
            diag_pulse: std::sync::Arc::default(),
            tx: tx.clone(),
            ctx: crate::look::typeface::test_context(),
        };
        Self {
            _home: home,
            _ws: ws,
            total_files,
            unsaved_asked,
            bridge,
            tx,
            ui_pump,
        }
    }

    fn shutdown(self) {
        drop(self.bridge);
        drop(self.tx);
        self.ui_pump.join().unwrap();
    }
}

#[cfg(unix)]
#[test]
fn mcp_cancellation_and_disconnect_stop_bridge_search_workers() {
    use serde_json::{Value, json};
    use std::io::{BufReader, Write};
    use std::os::unix::net::UnixStream;
    use std::time::Duration;

    let harness = LargeSearchHarness::new(3_000);
    let search_req = json!({
        "jsonrpc": "2.0", "id": 101, "method": "tools/call",
        "params": { "name": "search", "arguments": { "text": "token_" } }
    });

    // Case 1: MCP `notifications/cancelled` mid-search.
    super::bridge::clear_last_search_metrics();
    let (client, server_sock) = UnixStream::pair().unwrap();
    let mut bridge1 = harness.bridge.clone();
    let conn1 = std::thread::spawn(move || tiny_agent::mcp::serve_unix(server_sock, &mut bridge1));
    let mut writer = client.try_clone().unwrap();
    let mut reader = BufReader::new(client);
    writeln!(writer, "{search_req}").unwrap();
    writer.flush().unwrap();
    let wait1 = std::time::Instant::now();
    while (harness
        .unsaved_asked
        .load(std::sync::atomic::Ordering::Acquire)
        < 1
        || super::bridge::search_batches_seen() < 1)
        && wait1.elapsed() < Duration::from_secs(5)
    {
        std::thread::yield_now();
    }
    let cancel_msg = json!({
        "jsonrpc": "2.0", "method": "notifications/cancelled",
        "params": { "requestId": 101, "reason": "agent cancelled" }
    });
    writeln!(writer, "{cancel_msg}").unwrap();
    writeln!(
        writer,
        "{}",
        json!({ "jsonrpc": "2.0", "id": 102, "method": "ping" })
    )
    .unwrap();
    writer.flush().unwrap();

    let mut reply_line: Value =
        serde_json::from_str(&tiny_agent::rpc::read_line(&mut reader).unwrap().unwrap()).unwrap();
    if reply_line["id"] == 101 {
        reply_line =
            serde_json::from_str(&tiny_agent::rpc::read_line(&mut reader).unwrap().unwrap())
                .unwrap();
    }
    assert_eq!(reply_line["id"], 102);
    drop(writer);
    drop(reader);
    conn1.join().unwrap().unwrap();

    let m_cancel = super::bridge::last_search_metrics().expect("recorded cancel metrics");
    eprintln!(
        "MCP_CANCEL_METRICS visited_before={} visited_after={} stop_us={} remaining_workers={}",
        m_cancel.visited_before_cancel,
        m_cancel.visited_after_cancel,
        m_cancel.worker_stop_time.as_micros(),
        m_cancel.remaining_workers
    );
    assert!(m_cancel.visited_before_cancel > 0);
    if m_cancel.visited_before_cancel < harness.total_files {
        assert!(m_cancel.visited_after_cancel <= 4);
    }
    assert_eq!(m_cancel.remaining_workers, 0);

    // Case 2: Abrupt socket disconnect mid-search.
    super::bridge::clear_last_search_metrics();
    let (mut client2, server_sock2) = UnixStream::pair().unwrap();
    let mut bridge2 = harness.bridge.clone();
    let conn2 = std::thread::spawn(move || tiny_agent::mcp::serve_unix(server_sock2, &mut bridge2));
    writeln!(client2, "{search_req}").unwrap();
    client2.flush().unwrap();
    let wait2 = std::time::Instant::now();
    while (harness
        .unsaved_asked
        .load(std::sync::atomic::Ordering::Acquire)
        < 2
        || super::bridge::search_batches_seen() < 1)
        && wait2.elapsed() < Duration::from_secs(5)
    {
        std::thread::yield_now();
    }
    drop(client2);
    conn2.join().unwrap().unwrap();

    let m_disc = super::bridge::last_search_metrics().expect("recorded disconnect metrics");
    eprintln!(
        "MCP_DISCONNECT_METRICS visited_before={} visited_after={} stop_us={} remaining_workers={}",
        m_disc.visited_before_cancel,
        m_disc.visited_after_cancel,
        m_disc.worker_stop_time.as_micros(),
        m_disc.remaining_workers
    );
    assert!(m_disc.visited_before_cancel > 0);
    if m_disc.visited_before_cancel < harness.total_files {
        assert!(m_disc.visited_after_cancel <= 4);
    }
    assert_eq!(m_disc.remaining_workers, 0);
    harness.shutdown();
}

#[test]
fn dirty_tab_guard_changeset_revert_path_lease_and_warm_slot_mcp_routing() {
    use std::sync::mpsc::channel;
    let base = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../../.octocode/tmp/tiny-app-tests");
    std::fs::create_dir_all(&base).expect("tmp");
    let (home, ws1, ws2) = (
        tempfile::TempDir::new_in(&base).unwrap(),
        tempfile::TempDir::new_in(&base).unwrap(),
        tempfile::TempDir::new_in(&base).unwrap(),
    );
    let file_a = ws1.path().join("src_a.rs");
    std::fs::write(&file_a, "fn v1() {}\n").unwrap();
    let mut app = App::for_test(home.path().to_path_buf(), ws1.path().to_path_buf(), true);
    app.open_text(&file_a, None, true);
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(2);
    while app.tabs.is_empty() && std::time::Instant::now() < deadline {
        std::thread::sleep(std::time::Duration::from_millis(5));
        app.receive();
    }
    if let crate::app::Tab::Editor(ed) = &mut app.tabs[0] {
        ed.text = "fn dirty_user_edit() {}\n".to_owned();
        ed.dirty = true;
    }
    let (bad_tx, bad_rx) = channel();
    let mk_write = |content: &str, expected_revision: Option<String>, reply| Request {
        ticket: Ticket::default(),
        call: Call::Write {
            full: file_a.clone(),
            shown: "src_a.rs".into(),
            content: content.into(),
            expected_revision,
            reply,
        },
    };
    super::handle(&mut app, mk_write("fn clobber() {}\n", None, bad_tx));
    let err = bad_rx.recv().unwrap().unwrap().unwrap_err();
    assert!(err.to_string().contains("expectedRevision"), "{err}");

    let rev = tiny_agent::window::file_revision(b"fn dirty_user_edit() {}\n");
    let cs = &mut app.agent.changesets;
    assert!(
        cs.record_for_path(
            "claude-code",
            ws1.path(),
            "src_a.rs",
            Some("fn v1() {}\n"),
            true
        )
        .is_none()
    );
    let warn = cs.record_for_path("codex", ws1.path(), "src_a.rs", Some("fn v1() {}\n"), false);
    assert!(warn.is_some_and(|w| w.contains("claude-code") && w.contains("Advisory")));

    let (ok_tx, ok_rx) = channel();
    super::handle(&mut app, mk_write("fn agent_v2() {}\n", Some(rev), ok_tx));
    assert!(ok_rx.recv().unwrap().unwrap().is_ok());
    assert_eq!(
        std::fs::read_to_string(&file_a).unwrap(),
        "fn agent_v2() {}\n"
    );
    app.revert_agent_changeset("claude-code");
    super::revert::tests::pump_until(&mut app, |_| std::fs::read(&file_a).unwrap() == b"fn v1() {}\n");

    let ws1_tx = app.tx.clone();
    app.switch_workspace(tiny_config::WorkspaceSpec::SingleFolder(
        ws2.path().to_path_buf(),
    ));
    let (ctx_tx, ctx_rx) = channel();
    ws1_tx
        .send(crate::app::Msg::Agent(Request {
            ticket: Ticket::default(),
            call: Call::Context { reply: ctx_tx },
        }))
        .unwrap();
    app.poll_parked_workspaces();
    assert_eq!(ctx_rx.try_recv().unwrap()["warm"], true);
}
