//! Real processes: a stand-in CLI and a stand-in ACP agent run side by side and share the
//! one list; a CLI conversation outlives its in-memory state through the store.
#![cfg(unix)]
use std::os::unix::fs::PermissionsExt;
use std::time::{Duration, Instant};

use super::super::Action;
use super::super::model::{Group, Status, Target, grouped};
use super::loaded;
use crate::agent::acp::AcpPhase;
use crate::agent::cli_chat::CliChat;
use crate::app::App;
use tiny_core::agent::cli::headless::Provider;
use tiny_core::config::{AgentKind, AgentProfile, AuthKind};

const PEER: &str = r"
import json,sys
def send(**obj): print(json.dumps(dict(jsonrpc='2.0',**obj)),flush=True)
turn=None
for line in sys.stdin:
    obj=json.loads(line); method=obj.get('method')
    if method=='initialize': send(id=obj['id'],result=dict(protocolVersion=1,agentCapabilities={}))
    elif method=='session/new': send(id=obj['id'],result=dict(sessionId='s'))
    elif method=='session/prompt':
        turn=obj['id']
        send(id=77,method='session/request_permission',params=dict(sessionId='s',toolCall=dict(toolCallId='c',title='Approve'),options=[dict(optionId='allow',name='Allow once',kind='allow_once')]))
    elif method=='session/cancel': send(id=turn,result=dict(stopReason='cancelled'))
";

fn fake_cli(dir: &std::path::Path, body: &str) -> std::path::PathBuf {
    let cli = dir.join("fake-claude");
    std::fs::write(&cli, format!("#!/bin/sh\n{body}")).unwrap();
    std::fs::set_permissions(&cli, std::fs::Permissions::from_mode(0o755)).unwrap();
    cli
}

#[track_caller]
fn pump(app: &mut App, done: impl Fn(&App) -> bool) {
    let deadline = Instant::now() + Duration::from_secs(30);
    while !done(app) {
        app.receive();
        let ctx = app.ctx.clone();
        let _ = app.agent.cli_chat.poll_slice(&ctx, 64);
        assert!(Instant::now() < deadline, "timed out");
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// V3: a finished turn is saved; a fresh CLI state restored from the window's checkpoint
/// gets the turn back from the store, keeps the CLI's resume id, and Recent reopens it.
#[test]
fn a_cli_conversation_survives_losing_its_state_and_reopens_from_recent() {
    let (home, root) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let cli = fake_cli(
        home.path(),
        "echo '{\"type\":\"assistant\",\"session_id\":\"s1\",\"message\":{\"content\":[{\"type\":\"text\",\"text\":\"PONG\"}]}}'\n",
    );
    let mut app = App::for_test(home.path().into(), root.path().into(), true);
    app.attach_cli_history();
    loaded(&mut app);
    app.agent.cli_chat.available = vec![(Provider::Claude, Some(cli))];
    app.agent.cli_chat.active_mut().provider = Provider::Claude;
    app.agent.cli_chat.active_mut().draft = "ping".into();
    app.send_cli_chat();
    pump(&mut app, |a| !a.agent.cli_chat.running());
    app.agent.cli_chat.history.as_mut().unwrap().flush();
    let checkpoint = app.agent.cli_chat.checkpoint();
    assert!(checkpoint[0].history.is_some());

    let available = std::mem::take(&mut app.agent.cli_chat.available);
    app.agent.cli_chat = CliChat::default();
    app.agent.cli_chat.available = available;
    app.agent.cli_chat.restore(checkpoint, 0);
    app.attach_cli_history();
    loaded(&mut app);
    let session = app.agent.cli_chat.active();
    assert_eq!(session.resume.as_deref(), Some("s1"));
    assert_eq!(
        (
            session.turns[0].prompt.as_str(),
            session.turns[0].reply.as_str()
        ),
        ("ping", "PONG")
    );
    let tab = session.id;
    app.apply_session_action(Action::Close(tab));
    let recent = grouped(app.session_rows(), "");
    let (group, rows) = &recent[0];
    assert_eq!(*group, Group::Recent, "closed, it is a saved conversation");
    app.apply_session_action(Action::Open(rows[0].target.clone()));
    assert_eq!(app.agent.cli_chat.active().resume.as_deref(), Some("s1"));
    assert_eq!(app.agent.cli_chat.active().turns.len(), 1);
}

/// V4: a CLI turn runs while an ACP chat waits for a decision and another ACP chat is on
/// show; the list shows all three in urgency order, and opening the waiting chat leaves the
/// CLI turn running.
#[test]
fn cli_and_acp_chats_run_side_by_side_in_one_list() {
    let base =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../.octocode/tmp/sessions");
    std::fs::create_dir_all(&base).unwrap();
    let scratch = tempfile::tempdir_in(base).unwrap();
    let (home, root) = (scratch.path().join("home"), scratch.path().join("root"));
    std::fs::create_dir_all(&root).unwrap();
    let peer = scratch.path().join("peer.py");
    std::fs::write(&peer, PEER).unwrap();
    let cli = fake_cli(scratch.path(), "sleep 30\n");
    let mut app = App::for_test(home, root, true);
    app.config.agent.mcp = false;
    app.config.agent.profiles.insert(
        "peer".into(),
        AgentProfile {
            kind: AgentKind::Acp,
            program: Some("python3".into()),
            args: vec![peer.to_string_lossy().into_owned()],
            auth: AuthKind::External,
            ..Default::default()
        },
    );
    app.config.agent.default_profile = Some("peer".into());
    app.sync_agent_profile();
    app.connect_chat_in_place();
    pump(&mut app, |a| a.agent.acp.session_id.is_some());
    app.send_acp_prompt("hold");
    pump(&mut app, |a| !a.agent.acp.pending.is_empty());
    let waiting = app.agent.acp.connection_id;
    app.start_new_acp_session();
    pump(&mut app, |a| {
        a.agent.acp.session_id.is_some() && a.agent.acp.connection_id != waiting
    });

    app.agent.cli_chat.available = vec![(Provider::Claude, Some(cli))];
    app.agent.cli_chat.active_mut().provider = Provider::Claude;
    app.agent.cli_chat.active_mut().draft = "long job".into();
    app.send_cli_chat();
    assert!(app.agent.cli_chat.running());

    let groups = grouped(app.session_rows(), "");
    let open: Vec<_> = groups[0].1.iter().map(|r| (r.kind, r.status)).collect();
    assert_eq!(groups[0].0, Group::Open);
    assert_eq!(
        open,
        [
            ("ACP", Status::NeedsDecision),
            ("CLI", Status::Running),
            ("ACP", Status::Idle),
        ]
    );
    let target = groups[0].1[0].target.clone();
    assert!(matches!(target, Target::Agent { generation: Some(g), .. } if g == waiting));
    app.apply_session_action(Action::Open(target));
    assert_eq!(
        app.agent.acp.connection_id, waiting,
        "the waiting chat is on show"
    );
    assert_eq!(app.agent.acp.phase, AcpPhase::Busy);
    assert!(
        app.agent.cli_chat.running(),
        "opening it left the CLI turn running"
    );
    let cli_row = Target::Cli(app.agent.cli_chat.active().id);
    app.apply_session_action(Action::Stop(cli_row));
    pump(&mut app, |a| !a.agent.cli_chat.running());
}
