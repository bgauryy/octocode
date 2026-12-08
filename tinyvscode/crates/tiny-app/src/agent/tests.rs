use std::fs::{read, read_to_string, write};
use std::path::Path;
use std::process::Command;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use eframe::egui;
use serde_json::{Value, json};
use tiny_agent::acp::{AcpCapabilities, AcpEvent, PermissionOption, ToolUpdate};
use tiny_agent::event::{AgentEvent, Outcome};

use super::acp::ChatEntry;
use super::{Call, Request, Ticket};
use crate::app::App;

const MOCK_WT_ACP_PY: &str = "import json,os,sys\nfor l in sys.stdin:\n m=json.loads(l);mt,i=m.get('method'),m.get('id')\n if mt=='initialize':r={'protocolVersion':1,'agentInfo':{'name':'mock-wt'},'agentCapabilities':{}}\n elif mt=='session/new':r={'sessionId':'wt-sess-1'}\n elif mt=='session/prompt':\n  t=m['params']['prompt'][0]['text'];s=os.environ.get('TINYEDITOR_SOCKET','')\n  sys.stdout.write(json.dumps({'jsonrpc':'2.0','method':'session/update','params':{'sessionId':'wt-sess-1','update':{'sessionUpdate':'agent_message_chunk','content':{'type':'text','text':f'ECHO:{t}|SOCK:{s}'}}}})+'\\n');r={'stopReason':'end_turn'}\n else:continue\n sys.stdout.write(json.dumps({'jsonrpc':'2.0','id':i,'result':r})+'\\n');sys.stdout.flush()\n";

fn req(call: Call) -> Request {
    Request {
        ticket: Ticket::default(),
        call,
    }
}

fn tmp_dir() -> tempfile::TempDir {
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

fn sample_acp_events() -> Vec<AcpEvent> {
    let s = "sess-42".to_owned();
    let cap = AcpCapabilities {
        agent_name: "cursor-agent".into(),
        agent_version: Some("1.0".into()),
        can_load_session: true,
        can_list_sessions: true,
    };
    let tool = |outcome, locations, has_diff| AcpEvent::ToolCall {
        session_id: s.clone(),
        update: ToolUpdate {
            id: "tc-1".into(),
            title: "Edit file".into(),
            outcome,
            locations,
            has_diff,
        },
    };
    let opt = PermissionOption {
        option_id: "allow".into(),
        name: "Allow once".into(),
        kind: "allow_once".into(),
    };
    let mut evs = vec![
        AcpEvent::Initialized(cap),
        AcpEvent::SessionReady {
            session_id: s.clone(),
        },
    ];
    for t in ["Checking ", "file."] {
        evs.push(AcpEvent::ThoughtChunk {
            session_id: s.clone(),
            text: t.into(),
        });
    }
    for t in ["Updated ", "`src_a.rs`."] {
        evs.push(AcpEvent::AgentChunk {
            session_id: s.clone(),
            text: t.into(),
        });
    }
    evs.extend([
        tool(Outcome::Running, vec![("src_a.rs".into(), Some(1))], true),
        tool(Outcome::Ok("done".into()), vec![], false),
        AcpEvent::PermissionRequest {
            request_id: 9,
            session_id: s.clone(),
            title: "Allow write?".into(),
            options: vec![opt],
        },
        AcpEvent::TurnFinished {
            session_id: s,
            stop_reason: "end_turn".into(),
        },
    ]);
    evs
}

#[test]
fn acp_chunks_coalesce_and_tool_calls_feed_both_chat_and_activity_panel() {
    let (home, ws) = (tmp_dir(), tmp_dir());
    write(ws.path().join("src_a.rs"), "fn main() {}\n").unwrap();
    let mut app = App::for_test(home.path().into(), ws.path().into(), true);
    app.config.agent.mcp = false;
    app.config.agent.protocol = tiny_config::AgentProtocol::Acp;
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
        ChatEntry::Tool(t) if t.locations.len() == 1 && t.has_diff && matches!(t.outcome, Outcome::Ok(_))
    ));

    app.show_agent_panel = true;
    let ctx = crate::look::typeface::test_context();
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
    assert!(crate::shell::smoke::button_rect(&ctx, "acp-perm:Allow once").is_some());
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
        roots: Arc::new(std::sync::RwLock::new(roots)),
        locks: super::locks::FileLocks::default(),
        changesets: super::changeset::ChangesetTracker::default(),
        diag_pulse: Arc::default(),
        tx: tx.clone(),
        ctx: crate::look::typeface::test_context(),
    };
    let start_conn = |min_asked: usize| {
        super::bridge::clear_last_search_metrics();
        let (mut cli, srv) = UnixStream::pair().unwrap();
        let mut b = bridge.clone();
        let jh = std::thread::spawn(move || tiny_agent::mcp::serve_unix(srv, &mut b));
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
        serde_json::from_str(&tiny_agent::rpc::read_line(&mut r).unwrap().unwrap()).unwrap()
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

    let rev = tiny_agent::window::file_revision(b"fn dirty_user_edit() {}\n");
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
        app.agent
            .acp
            .inline_review
            .as_ref()
            .is_some_and(|r| r.files.len() == 1)
    });
    app.toggle_inline_review("claude-code");
    assert!(app.agent.acp.inline_review.is_none());

    app.revert_agent_changeset("claude-code");
    super::revert::tests::pump_until(&mut app, |_| read(&f).unwrap() == b"fn v1() {}\n");

    let ws1_tx = app.tx.clone();
    app.switch_workspace(tiny_config::WorkspaceSpec::SingleFolder(ws2.path().into()));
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
#[test]
fn worktree_slot_isolates_mcp_socket_and_routes_events_and_prompts_per_slot() {
    use std::io::{BufReader, Write};
    let (home, repo) = (tmp_dir(), tmp_dir());
    run_git(repo.path(), &["init"]);
    write(repo.path().join("lib.rs"), "pub fn v() -> u32 { 1 }\n").unwrap();
    run_git(repo.path(), &["add", "lib.rs"]);
    run_git(repo.path(), &["commit", "-m", "init"]);

    let script = home.path().join("mock_acp.py");
    write(&script, MOCK_WT_ACP_PY).unwrap();
    let mut app = App::for_test(home.path().into(), repo.path().into(), true);
    let r = super::roots::WorkspaceRoots::from_single(repo.path(), false).unwrap();
    app.agent =
        super::Agent::start_with_roots(home.path(), r, app.tx.clone(), app.ctx.clone()).unwrap();
    app.config.agent.command = Some(format!("python3 \"{}\"", script.display()));

    let main_sock = app.agent.socket().unwrap().to_path_buf();
    assert_eq!(app.spawn_worktree_acp_slot().unwrap(), 1);
    let slot0 = &app.agent.acp.worktree_slots[0];
    let wt_sock = slot0.socket().unwrap().to_path_buf();
    let wt_path = slot0.sandbox.worktree_path.clone();
    assert_ne!(wt_sock, main_sock);

    let (wt_c, req_str) = (
        wt_sock.clone(),
        r#"{"jsonrpc":"2.0","id":1,"method":"tools/call","params":{"name":"write","arguments":{"path":"lib.rs","content":"pub fn v() -> u32 { 99 }\n"}}}"#,
    );
    let mcp = std::thread::spawn(move || {
        let mut s = tiny_agent::LocalStream::connect(&wt_c).unwrap();
        writeln!(s, "{req_str}").unwrap();
        s.flush().unwrap();
        let line = tiny_agent::rpc::read_line(&mut BufReader::new(s))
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
    while app.agent.acp.worktree_slots[0].session_id.is_none() && Instant::now() < dl {
        app.drain_worktree_acp_events();
        std::thread::sleep(Duration::from_millis(5));
    }
    let sid = app.agent.acp.worktree_slots[0].session_id.as_deref();
    assert_eq!(sid, Some("wt-sess-1"));
    assert!(app.agent.acp.session_id.is_none() && app.agent.acp.entries.is_empty());

    app.send_acp_prompt("hello worktree");
    let dl = Instant::now() + Duration::from_secs(5);
    while app.agent.acp.worktree_slots[0].entries.len() < 2 && Instant::now() < dl {
        app.drain_worktree_acp_events();
        std::thread::sleep(Duration::from_millis(5));
    }
    assert!(app.agent.acp.entries.is_empty());
    let wt_e = &app.agent.acp.worktree_slots[0].entries;
    let exp = wt_sock.to_string_lossy().into_owned();
    assert!(matches!(&wt_e[0], ChatEntry::User(u) if u == "hello worktree"));
    assert!(
        matches!(&wt_e[1], ChatEntry::Agent { text, .. } if text.contains("ECHO:hello worktree") && text.contains(&exp))
    );

    app.close_worktree_acp_slot(0);
    assert!(app.agent.acp.worktree_slots.is_empty() && app.agent.acp.active_slot == 0);
    assert!(!wt_sock.exists());
}
