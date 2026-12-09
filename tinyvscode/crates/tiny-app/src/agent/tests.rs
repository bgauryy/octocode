use std::fs::{read, read_to_string, write};
use std::path::Path;
use std::process::Command;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use eframe::egui;
use serde_json::{Value, json};
mod chat_stream;
use chat_stream::sample_acp_events;
use tiny_core::agent::event::{AgentEvent, Outcome};

use super::acp::ChatEntry;
use super::{Call, Request, Ticket};
use crate::app::App;
#[test]
fn cancelled_lsp_and_diagnostics_do_not_wait_for_an_upstream_result() {
    use super::lsp_tools::{LspPlan, execute_lsp_plan};
    use tiny_core::agent::window::CallContext;

    let call = CallContext::new("lsp", None);
    call.cancel.cancel();
    let (_upstream, rx) = std::sync::mpsc::channel();
    let timeout = Duration::from_secs(2);
    let plan = LspPlan::Dispatched {
        server_name: "fixture".into(),
        roots: super::WorkspaceRoots::default(),
        rx,
        timeout,
    };
    let start = Instant::now();
    assert!(execute_lsp_plan(plan, &call).is_err());
    let diagnostics = super::DiagPulse::default();
    diagnostics.wait_since(diagnostics.current(), timeout, &call.cancel);
    assert!(start.elapsed() < timeout);
}

fn req(call: Call) -> Request {
    Request {
        ticket: Ticket::default(),
        call,
    }
}

pub(super) fn tmp_dir() -> tempfile::TempDir {
    let base = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../.octocode/tmp/tiny-app-tests");
    std::fs::create_dir_all(&base).expect("tmp");
    tempfile::TempDir::new_in(&base).unwrap()
}

fn run_git(repo: &Path, args: &[&str]) {
    let mut c = Command::new("git");
    c.arg("-C")
        .arg(repo)
        .args(["-c", "user.name=t", "-c", "user.email=t@t"])
        .args(args);
    assert!(
        c.env("GIT_TERMINAL_PROMPT", "0")
            .output()
            .unwrap()
            .status
            .success(),
        "git {args:?}"
    );
}

#[test]
fn a_request_is_either_taken_or_given_up_never_both() {
    let (taken, given_up) = (Ticket::default(), Ticket::default());
    assert!(taken.take() && !taken.abandon() && !taken.take());
    assert!(given_up.abandon() && !given_up.take());
}

#[test]
fn acp_chunks_coalesce_and_tool_calls_feed_both_chat_and_activity_panel() {
    let (home, ws) = (tmp_dir(), tmp_dir());
    let mut app = App::for_test(home.path().into(), ws.path().into(), true);
    write(ws.path().join("src_a.rs"), "fn main() {}\n").unwrap();
    app.config.agent.mcp = false;
    app.config.agent.protocol = tiny_core::config::AgentProtocol::Acp;
    let ev = AgentEvent::now("mcp.1", "claude-code", "edit", Outcome::Ok(String::new()))
        .with_target("src_a.rs", Some(1), true);
    super::handle(&mut app, req(Call::Record(ev)));
    for e in sample_acp_events() {
        app.on_acp_event(e);
    }
    let ent = &app.agent.acp.entries;
    assert_eq!(app.agent.acp.session_id.as_deref(), Some("sess-42"));
    assert_eq!((ent.len(), app.agent.activity.len()), (4, 2));
    assert!(matches!(&ent[0], ChatEntry::Thought { text, .. } if text == "Checking file."));
    assert!(matches!(&ent[1], ChatEntry::Agent { text, .. } if text == "Updated `src_a.rs`."));
    assert!(matches!(
        &ent[2],
        ChatEntry::Tool(t) if t.title == "Edit file" && t.locations.len() == 1 && t.has_diff && matches!(t.outcome, Outcome::Ok(_))
    ));

    let activity = app.agent.activity.iter().next().unwrap();
    assert_eq!(
        (activity.tool.as_str(), activity.path.as_deref()),
        ("Edit file", Some("src_a.rs"))
    );
    app.show_agent_panel = true;
    let ctx = tiny_ui::typeface::test_context();
    let rect = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(900.0, 600.0));
    let mut run = |tab| {
        app.agent.tab = tab;
        let inp = egui::RawInput {
            screen_rect: Some(rect),
            ..Default::default()
        };
        ctx.run_ui(inp, |ui| app.right_panel(ui))
            .textures_delta
            .clear();
    };
    run(super::AgentTab::Chat);
    assert!(crate::shell::smoke::button_rect(&ctx, "acp-perm:Allow once").is_none());
    assert!(crate::shell::smoke::button_rect(&ctx, "acp-tool:tc-1").is_some());
    run(super::AgentTab::Activity);
    assert!(crate::shell::smoke::button_rect(&ctx, "activity:0").is_some());
}

#[cfg(unix)]
#[test]
fn mcp_cancellation_and_disconnect_stop_bridge_search_workers() {
    use std::io::{BufReader, Write};
    use std::os::unix::net::UnixStream;
    let (home, ws, total) = (tmp_dir(), tmp_dir(), 3_000usize);
    let body = "pub fn compute_step(v: usize) -> usize { v.wrapping_mul(31) }\n".repeat(192);
    let wp = ws.path();
    for d in 0..60 {
        std::fs::create_dir_all(wp.join(format!("crate_{d:02}/src"))).unwrap();
    }
    for i in 0..total {
        write(
            wp.join(format!("crate_{:02}/src/mod_{i:04}.rs", i % 60)),
            format!("{body}// token_{i}\n"),
        )
        .unwrap();
    }
    let asked = Arc::new(AtomicUsize::new(0));
    let asked_p = Arc::clone(&asked);
    let (tx, rx) = std::sync::mpsc::channel();
    let pump = std::thread::spawn(move || {
        while let Ok(crate::app::Msg::Agent(mut req)) = rx.recv() {
            if req.ticket.take()
                && let Call::Unsaved { reply } = &mut req.call
            {
                let _ = reply.send(Vec::new());
                asked_p.fetch_add(1, Ordering::Release);
            }
        }
    });
    let roots = super::roots::WorkspaceRoots::from_single(wp, false).unwrap();
    let bridge = super::bridge::Bridge {
        home: home.path().into(),
        worktree: false,
        has_plugin_host: true,
        roots: Arc::new(std::sync::RwLock::new(roots)),
        locks: super::locks::FileLocks::default(),
        changesets: super::changeset::ChangesetTracker::default(),
        diag_pulse: Arc::default(),
        dispatch: super::gui_dispatch(tx.clone()),
        wake: super::gui_wake(tiny_ui::typeface::test_context()),
    };
    let start_conn = |min_asked: usize| {
        super::bridge::clear_last_search_metrics();
        let (mut cli, srv) = UnixStream::pair().unwrap();
        let mut b = bridge.clone();
        let jh = std::thread::spawn(move || tiny_core::agent::mcp::serve_unix(srv, &mut b));
        let req = json!({"jsonrpc":"2.0","id":101,"method":"tools/call","params":{"name":"search","arguments":{"text":"token_"}}});
        writeln!(cli, "{req}").unwrap();
        cli.flush().unwrap();
        let t0 = Instant::now();
        while t0.elapsed() < Duration::from_secs(5)
            && (asked.load(Ordering::Acquire) < min_asked
                || super::bridge::search_batches_seen() < 1)
        {
            std::thread::yield_now();
        }
        (cli, jh)
    };
    let assert_stopped = || {
        let m = super::bridge::last_search_metrics().expect("metrics");
        assert!(m.visited_before_cancel > 0 && m.remaining_workers == 0);
        assert!(m.visited_before_cancel >= total || m.visited_after_cancel <= 4);
    };
    let (cli1, c1) = start_conn(1);
    let (mut w, mut r) = (cli1.try_clone().unwrap(), BufReader::new(cli1));
    let cancel = r#"{"jsonrpc":"2.0","method":"notifications/cancelled","params":{"requestId":101,"reason":"cancel"}}"#;
    let ping = r#"{"jsonrpc":"2.0","id":102,"method":"ping"}"#;
    writeln!(w, "{cancel}\n{ping}").unwrap();
    w.flush().unwrap();
    let mut read_v = || -> Value {
        serde_json::from_str(&tiny_core::agent::rpc::read_line(&mut r).unwrap().unwrap()).unwrap()
    };
    let mut rep = read_v();
    if rep["id"] == 101 {
        rep = read_v();
    }
    assert_eq!(rep["id"], 102);
    drop((w, r));
    c1.join().unwrap().unwrap();
    assert_stopped();
    let (cli2, c2) = start_conn(2);
    drop(cli2);
    c2.join().unwrap().unwrap();
    assert_stopped();
    drop((bridge, tx));
    pump.join().unwrap();
}

#[test]
fn dirty_tab_guard_changeset_revert_path_lease_and_warm_slot_mcp_routing() {
    use std::sync::mpsc::channel;
    let (home, ws1, ws2) = (tmp_dir(), tmp_dir(), tmp_dir());
    let f = ws1.path().join("src_a.rs");
    write(&f, "fn v1() {}\n").unwrap();
    let mut app = App::for_test(home.path().into(), ws1.path().into(), true);
    app.open_text(&f, None, true);
    super::revert::tests::pump_until(&mut app, |a| !a.tabs.is_empty());
    if let crate::app::Tab::Editor(ed) = &mut app.tabs[0] {
        ed.text = "fn dirty_user_edit() {}\n".into();
        ed.dirty = true;
    }
    let mk = |content: &str, expected_revision, reply| Request {
        ticket: Ticket::default(),
        call: Call::Write {
            full: f.clone(),
            shown: "src_a.rs".into(),
            content: content.into(),
            expected_revision,
            reply,
        },
    };
    let (btx, brx) = channel();
    super::handle(&mut app, mk("fn clobber() {}\n", None, btx));
    let err = brx.recv().unwrap().unwrap().unwrap_err().to_string();
    assert!(err.contains("expectedRevision"), "{err}");

    let rev = tiny_core::agent::window::file_revision(b"fn dirty_user_edit() {}\n");
    let (cs, p, v1) = (&app.agent.changesets, ws1.path(), Some("fn v1() {}\n"));
    let r1 = cs.record_for_path("claude-code", p, "src_a.rs", v1, true);
    let r2 = cs.record_for_path("codex", p, "src_a.rs", v1, false);
    assert!(
        r1.is_none() && r2.is_some_and(|w| w.contains("claude-code") && w.contains("Advisory"))
    );

    let (otx, orx) = channel();
    super::handle(&mut app, mk("fn agent_v2() {}\n", Some(rev), otx));
    assert!(orx.recv().unwrap().unwrap().is_ok());
    assert_eq!(read_to_string(&f).unwrap(), "fn agent_v2() {}\n");

    app.toggle_inline_review("claude-code");
    super::revert::tests::pump_until(&mut app, |app| {
        app.active_inline_review()
            .is_some_and(|r| r.files.len() == 1)
    });
    app.toggle_inline_review("claude-code");
    assert!(app.active_inline_review().is_none());

    app.revert_agent_changeset("claude-code");
    super::revert::tests::pump_until(&mut app, |_| read(&f).unwrap() == b"fn v1() {}\n");

    let ws1_tx = app.tx.clone();
    app.switch_workspace(tiny_core::config::WorkspaceSpec::SingleFolder(
        ws2.path().into(),
    ));
    let (ctx_tx, ctx_rx) = channel();
    ws1_tx
        .send(crate::app::Msg::Agent(req(Call::Context { reply: ctx_tx })))
        .unwrap();
    app.poll_parked_workspaces();
    assert_eq!(ctx_rx.try_recv().unwrap()["warm"], true);
}

#[test]
fn snapshot_spill_survives_git_gc_and_works_outside_git_repos() {
    let (gd, ng) = (tmp_dir(), tmp_dir());
    run_git(gd.path(), &["init"]);
    let payload = "a".repeat(300 * 1024);
    let tr = super::changeset::ChangesetTracker::default();
    tr.record_for_path("claude", gd.path(), "big.rs", Some(&payload), true);
    run_git(gd.path(), &["gc", "--prune=now"]);
    tr.record_for_path("codex", ng.path(), "notes.txt", Some(&payload), true);
    assert_eq!(tr.inline_heap_bytes(), 0);
    for cli in ["claude", "codex"] {
        let got = tr.peek_client(cli).unwrap().files[0].read_before_text();
        assert_eq!(got.as_deref(), Some(payload.as_str()));
    }
}

#[cfg(unix)]
mod reconnect;

#[cfg(unix)]
#[test]
fn worktree_slot_isolates_mcp_socket_and_routes_events_and_prompts_per_slot() {
    use std::io::{BufReader, Write};
    let (home, repo) = (tmp_dir(), tmp_dir());
    run_git(repo.path(), &["init"]);
    write(repo.path().join("lib.rs"), "pub fn v() -> u32 { 1 }\n").unwrap();
    run_git(repo.path(), &["add", "lib.rs"]);
    run_git(repo.path(), &["commit", "-m", "init"]);

    let script = home.path().join("mock_acp.py");
    write(&script, reconnect::MOCK_WT_ACP_PY).unwrap();
    let mut app = App::for_test(home.path().into(), repo.path().into(), true);
    let r = super::roots::WorkspaceRoots::from_single(repo.path(), false).unwrap();
    app.agent =
        super::Agent::start_with_roots(home.path(), r, app.tx.clone(), app.ctx.clone(), true)
            .unwrap();
    app.config.agent.command = Some(format!("python3 \"{}\"", script.display()));

    let main_sock = app.agent.socket().unwrap().to_path_buf();
    assert_eq!(app.spawn_worktree_acp_slot().unwrap(), 1);
    let slot0 = &app.agent.acp.worktree_slots[0];
    let wt_sock = slot0.socket().unwrap().to_path_buf();
    let wt_path = slot0.sandbox.worktree_path.clone();
    assert_ne!(wt_sock, main_sock);
    assert!(!app.show_agent_panel && app.chat_editor_index().is_none());

    let (wt_c, req_str) = (
        wt_sock.clone(),
        r#"{"jsonrpc":"2.0","id":1,"method":"tools/call","params":{"name":"write","arguments":{"path":"lib.rs","content":"pub fn v() -> u32 { 99 }\n"}}}"#,
    );
    let mcp = std::thread::spawn(move || {
        let mut s = tiny_core::agent::LocalStream::connect(&wt_c).unwrap();
        writeln!(s, "{req_str}").unwrap();
        s.flush().unwrap();
        let line = tiny_core::agent::rpc::read_line(&mut BufReader::new(s))
            .unwrap()
            .unwrap();
        serde_json::from_str::<Value>(&line).unwrap()
    });
    super::revert::tests::pump_until(&mut app, |_| mcp.is_finished());
    assert!(mcp.join().unwrap().get("error").is_none());
    let got_wt = read_to_string(wt_path.join("lib.rs")).unwrap();
    let got_main = read_to_string(repo.path().join("lib.rs")).unwrap();
    assert_eq!(got_wt, "pub fn v() -> u32 { 99 }\n");
    assert_eq!(got_main, "pub fn v() -> u32 { 1 }\n");

    let dl = Instant::now() + Duration::from_secs(5);
    while app.agent.acp.worktree_slots[0].models.is_none() && Instant::now() < dl {
        app.receive_scheduled(&app.ctx.clone());
        std::thread::sleep(Duration::from_millis(5));
    }
    let sid = app.agent.acp.worktree_slots[0].session_id.as_deref();
    assert_eq!(sid, Some("wt-sess-1"));
    assert!(app.agent.acp.session_id.is_none() && app.agent.acp.entries.is_empty());

    app.choose_chat_model(1, "second");
    let dl = Instant::now() + Duration::from_secs(5);
    while app.agent.acp.worktree_slots[0]
        .models
        .as_ref()
        .is_none_or(|m| m.current != "second")
        && Instant::now() < dl
    {
        app.receive_scheduled(&app.ctx.clone());
        std::thread::sleep(Duration::from_millis(5));
    }
    assert!(app.agent.acp.models.is_none());
    app.send_acp_prompt("hello worktree");
    let dl = Instant::now() + Duration::from_secs(5);
    while app.agent.acp.worktree_slots[0].phase != super::acp::AcpPhase::Idle && Instant::now() < dl
    {
        app.receive_scheduled(&app.ctx.clone());
        std::thread::sleep(Duration::from_millis(5));
    }
    let slot = &app.agent.acp.worktree_slots[0];
    assert!(app.agent.acp.entries.is_empty() && slot.phase == super::acp::AcpPhase::Idle);
    let wt_e = &slot.entries;
    let exp = wt_sock.to_string_lossy().into_owned();
    assert!(matches!(&wt_e[0], ChatEntry::User(u) if u == "hello worktree"));
    assert!(
        matches!(&wt_e[1], ChatEntry::Agent { text, .. } if text.contains("ECHO:hello worktree") && text.contains(&exp) && text.contains("MODEL:second"))
    );

    reconnect::verify_reconnect(&mut app, &wt_sock, &wt_path);
    app.close_worktree_acp_slot(0);
    assert!(app.agent.acp.worktree_slots.is_empty() && app.agent.acp.active_slot == 0);
    assert!(!wt_sock.exists());
}
