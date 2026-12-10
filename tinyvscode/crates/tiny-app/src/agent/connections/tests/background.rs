//! A chat on a profile the user switched away from keeps running: its events, approvals and
//! queued prompts are applied while another profile is on show.
use super::*;
use std::time::{Duration, Instant};

pub(super) const PEER: &str = r"
import json,sys
name=sys.argv[1]
def send(**obj): print(json.dumps(dict(jsonrpc='2.0',**obj)),flush=True)
def say(text): send(method='session/update',params=dict(sessionId='same',update=dict(sessionUpdate='agent_message_chunk',content=dict(type='text',text=text))))
turn=None
for line in sys.stdin:
    obj=json.loads(line); method=obj.get('method')
    if method=='initialize': send(id=obj['id'],result=dict(protocolVersion=1,agentCapabilities={}))
    elif method=='session/new': send(id=obj['id'],result=dict(sessionId='same'))
    elif method=='session/prompt':
        turn=obj['id']; text=obj['params']['prompt'][0]['text']
        if text=='ask':
            send(id=77,method='session/request_permission',params=dict(sessionId='same',toolCall=dict(toolCallId='call',title='Approve '+name),options=[dict(optionId='allow',name='Allow once',kind='allow_once')]))
        else:
            say(name+' says '+text); send(id=turn,result=dict(stopReason='end_turn'))
    elif obj.get('id')==77 and 'result' in obj:
        say(name+' approved'); send(id=turn,result=dict(stopReason='end_turn'))
    elif method=='session/cancel': send(id=turn,result=dict(stopReason='cancelled'))
";

#[track_caller]
pub(super) fn pump(app: &mut App, done: impl Fn(&App) -> bool) {
    let deadline = Instant::now() + Duration::from_secs(30);
    let ctx = app.ctx.clone();
    while !done(app) {
        // The window's own drain, which also applies what profiles not on show received.
        app.receive_scheduled(&ctx);
        assert!(Instant::now() < deadline, "phase {:?}", app.agent.acp.phase);
        std::thread::sleep(Duration::from_millis(2));
    }
}

pub(super) fn parked<'a>(app: &'a App, name: &str) -> &'a AcpSession {
    let key = profile_key(&app.config, Some(name)).expect("configured profile");
    &app.agent.connections.inactive[&key].0
}

pub(super) fn said(entries: &[ChatEntry], wanted: &str) -> bool {
    entries
        .iter()
        .any(|entry| matches!(entry, ChatEntry::Agent { text, .. } if text.contains(wanted)))
}

/// A window whose profiles `alpha` and `beta` each run the fake agent under their own name.
pub(super) fn two_profiles() -> (tempfile::TempDir, App) {
    let base = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../../.octocode/tmp/multi-session");
    std::fs::create_dir_all(&base).unwrap();
    let scratch = tempfile::tempdir_in(base).unwrap();
    let root = scratch.path().join("workspace");
    std::fs::create_dir_all(&root).unwrap();
    let peer = scratch.path().join("peer.py");
    std::fs::write(&peer, PEER).unwrap();
    let mut app = App::for_test(scratch.path().join("home"), root, true);
    app.config.agent.mcp = false;
    for name in ["alpha", "beta"] {
        app.config.agent.profiles.insert(
            name.into(),
            AgentProfile {
                kind: AgentKind::Acp,
                program: Some("python3".into()),
                args: vec![peer.to_string_lossy().into_owned(), name.into()],
                auth: AuthKind::External,
                ..Default::default()
            },
        );
    }
    (scratch, app)
}

/// Whether the notification center holds a notice whose title contains `text`.
pub(super) fn noticed(app: &App, text: &str) -> bool {
    let center = &app.notifications.center;
    center.visible().any(|n| n.title.contains(text))
        || center
            .history()
            .any(|record| record.notification.title.contains(text))
}

#[test]
fn a_profile_left_in_the_background_keeps_working_and_stays_reachable() {
    let (_scratch, mut app) = two_profiles();
    app.config.agent.default_profile = Some("alpha".into());
    app.sync_agent_profile();
    // The prompt waits in alpha's queue for the handshake, which ends after the switch.
    app.send_acp_prompt("ask");
    let alpha = app.agent.acp.connection_id;
    app.select_agent_profile("beta".into());
    assert_eq!(app.current_profile_name(), Some("beta"));
    pump(&mut app, |a| !parked(a, "alpha").pending.is_empty());
    assert!(app.agent.acp.entries.is_empty() && app.agent.acp.client.is_none());
    assert_eq!(app.profile_status("alpha"), Some("Needs your decision"));
    assert_eq!(app.profile_status("beta"), None);
    // The notice names the profile, since the chat it speaks for is not on show.
    assert!(
        noticed(&app, "alpha · "),
        "the approval notice names its profile"
    );

    app.send_acp_prompt("hello");
    pump(&mut app, |a| {
        a.agent.acp.phase == AcpPhase::Idle && said(&a.agent.acp.entries, "beta says hello")
    });
    assert_eq!(parked(&app, "alpha").pending.len(), 1);

    app.select_agent_profile("alpha".into());
    assert_eq!(app.agent.acp.connection_id, alpha);
    let id = app.agent.acp.pending[0].request_id;
    app.answer_active_acp_permission(id, "allow");
    pump(&mut app, |a| {
        a.agent.acp.phase == AcpPhase::Idle && said(&a.agent.acp.entries, "alpha approved")
    });
    assert!(!said(&app.agent.acp.entries, "beta"));
    assert!(said(&parked(&app, "beta").entries, "beta says hello"));
    assert_eq!(app.profile_status("beta"), Some("Ready"));
}
