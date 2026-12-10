use super::*;
use crate::agent::acp::NoteKind;

const AGENT: &str = r#"
import sys,json
profile=sys.argv[1]
model="small"
def options():
    return [dict(id="provider-model",type="select",category="model",currentValue=model,name="Model",options=[dict(group="all",name="Available",options=[dict(value=x,name=x.title()) for x in ["small","large"]])])]
def send(obj):
    print(json.dumps(dict(jsonrpc="2.0",**obj)),flush=True)
def done(request,result):
    send(dict(id=request,result=result))
def say(text):
    send(dict(method="session/update",params=dict(sessionId="same-session",update=dict(sessionUpdate="agent_message_chunk",content=dict(type="text",text=text)))))
for line in sys.stdin:
    obj=json.loads(line)
    method=obj.get("method")
    if method=="initialize":
        done(obj["id"],dict(protocolVersion=1,agentCapabilities={}))
    elif method=="session/new":
        done(obj["id"],dict(sessionId="same-session",configOptions=options()))
    elif method=="session/load":
        done(obj["id"],dict(configOptions=options()))
    elif method=="session/set_config_option":
        args=obj["params"]
        assert args["configId"]=="provider-model" and args["sessionId"]=="same-session"
        model=args["value"]
        done(obj["id"],dict(configOptions=options()))

    elif method=="session/prompt":
        turn=obj["id"]
        prompt=obj["params"]["prompt"][0]["text"]
        if prompt in ("permission alpha", "permission beta"):
            profile=prompt.split()[1]
        if prompt.startswith("permission"):
            send(dict(id=77,method="session/request_permission",params=dict(sessionId="same-session",toolCall=dict(toolCallId="call",title=profile),options=[dict(optionId=k,name=k,kind=v) for k,v in [("yes","allow_once"),("no","reject_once")]])))
        else:
            say(profile+" waiting on "+model)
            if profile=="beta": model="small"
            send(dict(method="session/update",params=dict(sessionId="same-session",update=dict(sessionUpdate="config_option_update",configOptions=options()))))
    elif obj.get("id")==77 and "result" in obj:
        selected=obj["result"]["outcome"].get("optionId")
        if selected is None: continue
        say(profile+" "+selected)
        done(turn,dict(stopReason="end_turn"))
    elif method=="session/cancel":
        say(profile+" cancelled")
        done(turn,dict(stopReason="cancelled"))
"#;

fn pump(app: &mut App, mut check: impl FnMut(&mut App) -> bool) {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(8);
    while !check(app) {
        assert!(
            std::time::Instant::now() < deadline,
            "Two-profile event missing"
        );
        app.receive();
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
}
fn has_answer(app: &App, wanted: &str) -> bool {
    app.agent
        .acp
        .entries
        .iter()
        .any(|entry| matches!(entry,ChatEntry::Agent{text,..} if text.contains(wanted)))
}
fn approval(app: &App) -> Option<u64> {
    app.agent
        .acp
        .pending
        .first()
        .map(|request| request.request_id)
}

#[test]
fn two_chat_panes_route_colliding_sessions_approvals_and_cancel_to_their_workers() {
    for profile in ["alpha", "beta"] {
        two_chat_panes_on(profile);
    }
}

fn two_chat_panes_on(dock_profile: &str) {
    let (home, _root, mut app) = fixture();
    let script = home.path().join("agent.py");
    std::fs::write(&script, AGENT).unwrap();
    for (id, p) in &mut app.config.agent.profiles {
        p.program = Some("python3".into());
        p.args = vec![script.to_string_lossy().into_owned(), id.clone()];
    }
    app.sync_agent_profile();
    app.place_chat_in_editor();
    app.agent.acp.draft = "editor draft".into();
    app.split_chat(dock_profile);
    assert_eq!(app.dock_profile(), Some(dock_profile));
    app.with_dock_chat(|app| {
        app.agent.acp.draft = "dock draft".into();
        app.send_acp_prompt("permission beta");
    });
    app.send_acp_prompt("permission alpha");
    pump(&mut app, |app| {
        approval(app).is_some() && app.with_dock_chat(|app| approval(app).is_some())
    });
    for i in 0..=crate::agent::acp::MAX_CHAT_ENTRIES {
        app.agent
            .acp
            .slot_mut(0)
            .unwrap()
            .push_entry(ChatEntry::note(NoteKind::Info, i.to_string()));
    }
    let id = approval(&app).unwrap();
    app.answer_active_acp_permission(id, "yes");
    app.answer_active_acp_permission(id, "no");
    assert!(approval(&app).is_none());
    app.with_dock_chat(|app| {
        assert_eq!(app.agent.acp.draft, "dock draft");
        let other = approval(app).unwrap();
        assert_eq!(id, other);
        app.answer_active_acp_permission(other, "no");
    });
    pump(&mut app, |app| {
        completed_answer(app, "alpha yes")
            && app.with_dock_chat(|app| completed_answer(app, "beta no"))
    });
    assert!(!has_answer(&app, "beta"));
    app.with_dock_chat(|app| {
        app.choose_chat_model(0, "large");
        assert_eq!(app.agent.acp.phase, AcpPhase::Configuring);
    });
    pump(&mut app, |app| {
        app.with_dock_chat(|app| {
            app.agent.acp.phase == AcpPhase::Idle
                && app
                    .agent
                    .acp
                    .models
                    .as_ref()
                    .is_some_and(|o| o.current == "large")
        })
    });
    assert_eq!(app.agent.acp.models.as_ref().unwrap().current, "small");

    app.send_acp_prompt("wait alpha");
    app.with_dock_chat(|app| app.send_acp_prompt("wait beta"));
    pump(&mut app, |app| {
        has_answer(app, "alpha waiting on small")
            && app.with_dock_chat(|app| {
                has_answer(app, "beta waiting on large")
                    && app
                        .agent
                        .acp
                        .models
                        .as_ref()
                        .is_some_and(|m| m.current == "small")
            })
    });
    app.with_dock_chat(|app| {
        app.choose_chat_model(0, "small");
        assert_eq!(app.agent.acp.phase, AcpPhase::Busy);
        app.cancel_active_acp();
    });
    pump(&mut app, |app| {
        app.with_dock_chat(|app| has_answer(app, "beta cancelled"))
    });
    assert_eq!(app.agent.acp.phase, AcpPhase::Busy);
    assert_eq!(app.agent.acp.draft, "editor draft");
    assert!(!has_answer(&app, "cancelled"));
    app.cancel_active_acp();
    pump(&mut app, |app| {
        has_answer(app, "alpha cancelled") && app.agent.acp.phase == AcpPhase::Idle
    });
    app.send_acp_prompt("permission cancel");
    pump(&mut app, |app| approval(app).is_some());
    app.cancel_active_acp();
    assert!(approval(&app).is_none());
    pump(&mut app, |app| app.agent.acp.phase == AcpPhase::Idle);
    app.switch_acp_session("same-session");
    pump(&mut app, |app| {
        app.agent
            .acp
            .models
            .as_ref()
            .is_some_and(|m| m.current == "small")
    });
}

#[test]
fn reverse_review_replies_survive_parking_and_only_open_in_the_originating_chat() {
    use crate::scm::diff::multi_buffer::MultiBufferReview;
    let (_home, root, mut app) = fixture();
    let other = tempfile::tempdir().unwrap();
    app.place_chat_in_editor();
    app.split_chat("alpha");
    app.agent.acp.session_id = Some("shared".into());
    let alpha = app.begin_inline_review("alpha");
    let beta = app.with_dock_chat(|app| {
        app.agent.acp.session_id = Some("shared".into());
        app.begin_inline_review("beta")
    });
    app.agent.acp.session_id = Some("other-session".into());
    app.switch_workspace(tiny_core::config::WorkspaceSpec::SingleFolder(
        other.path().into(),
    ));
    assert!(beta.send(MultiBufferReview::new("beta", vec![])).is_ok());
    assert!(alpha.send(MultiBufferReview::new("alpha", vec![])).is_ok());
    assert!(app.active_inline_review().is_none());
    app.switch_workspace(tiny_core::config::WorkspaceSpec::SingleFolder(
        root.path().into(),
    ));
    assert!(app.active_inline_review().is_none());
    app.with_dock_chat(|app| {
        assert_eq!(app.active_inline_review().unwrap().client, "beta");
    });
    app.agent.acp.session_id = Some("shared".into());
    assert_eq!(app.active_inline_review().unwrap().client, "alpha");
}

#[test]
fn same_profile_panes_keep_independent_resume_choices_in_shared_history() {
    let (_home, _root, mut app) = fixture();
    app.place_chat_in_editor();
    let primary_key = app.agent_session_key();
    let history = app.agent_history_key();
    app.store
        .as_ref()
        .unwrap()
        .set_choice(&primary_key, Some("primary-session"))
        .unwrap();
    app.split_chat("alpha");
    app.with_dock_chat(|app| {
        let dock_key = app.agent_session_key();
        let store = app.store.as_ref().unwrap();
        assert_eq!(app.agent_history_key(), history);
        assert_ne!(dock_key, primary_key);
        assert_eq!(store.choice(&dock_key).unwrap(), None);
        store.set_choice(&dock_key, Some("dock-session")).unwrap();
    });
    assert_eq!(app.agent_session_key(), primary_key);
    assert_eq!(
        app.store
            .as_ref()
            .unwrap()
            .choice(&primary_key)
            .unwrap()
            .as_deref(),
        Some("primary-session")
    );
}

#[test]
fn model_menu_connects_before_first_turn_and_uses_only_the_bound_sessions_options() {
    let (home, _root, mut app) = fixture();
    let script = home.path().join("model.py");
    std::fs::write(&script, AGENT
        .replace("agentCapabilities={}", "agentCapabilities=dict(loadSession=True)")
        .replace("elif method==\"session/load\":", "elif method==\"session/load\":\n        assert obj['params']['sessionId']=='same-session' and profile=='alpha'\n        model='large'")
    ).unwrap();
    for (id, profile) in &mut app.config.agent.profiles {
        profile.program = Some("python3".into());
        profile.args = vec![script.to_string_lossy().into_owned(), id.clone()];
    }
    app.sync_agent_profile();
    app.store
        .as_ref()
        .unwrap()
        .set_choice(&app.agent_session_key(), Some("same-session"))
        .unwrap();
    app.agent.acp.draft = "unsent on alpha".to_owned();
    app.connect_for_model_menu();
    assert!(!app.take_model_menu_request(0));
    app.select_agent_profile("beta".into());
    assert!(!app.take_model_menu_request(0));
    app.connect_for_model_menu();
    pump(&mut app, |app| app.take_model_menu_request(0));
    assert_eq!(app.agent.acp.models.as_ref().unwrap().current, "small");
    assert!(app.agent.acp.entries.is_empty());
    app.choose_chat_model(0, "large");
    pump(&mut app, |app| app.agent.acp.phase == AcpPhase::Idle);
    assert_eq!(app.agent.acp.models.as_ref().unwrap().current, "large");
    app.select_agent_profile("alpha".into());
    pump(&mut app, |app| app.take_model_menu_request(0));
    assert_eq!(app.agent.acp.models.as_ref().unwrap().current, "large");
    assert!(!app.take_model_menu_request(0));
    assert_eq!(app.agent.acp.draft, "unsent on alpha");
    assert!(app.agent.acp.entries.is_empty());
}

#[test]
fn unresponsive_stop_reconnects_without_losing_or_cross_sending_the_next_draft() {
    for can_load in [true, false] {
        let (home, _root, mut app) = fixture();
        let script = home.path().join("stalled_agent.py");
        let source = AGENT
            .replace(
                "agentCapabilities={}",
                &format!(
                    "agentCapabilities=dict(loadSession={})",
                    if can_load { "True" } else { "False" }
                ),
            )
            .replace(
                "elif method==\"session/cancel\":",
                "elif method==\"session/cancel\":\n        continue",
            );
        std::fs::write(&script, source).unwrap();
        let profile = app.config.agent.profiles.get_mut("alpha").unwrap();
        profile.program = Some("python3".into());
        profile.args = vec![script.to_string_lossy().into_owned(), "alpha".into()];
        app.send_acp_prompt("First request");
        pump(&mut app, |app| has_answer(app, "waiting on"));
        app.cancel_active_acp();
        assert_eq!(app.agent.acp.phase, AcpPhase::Cancelling);
        app.disconnect_stopping_chat();
        pump(&mut app, |app| app.agent.acp.client.is_none());
        assert!(
            has_answer(&app, "waiting on"),
            "partial reply stays available until reconnect"
        );
        app.send_acp_prompt("Follow up after reconnect");
        if can_load {
            pump(&mut app, |app| app.agent.acp.phase == AcpPhase::Busy);
            assert!(app.agent.acp.entries.iter().any(|entry| matches!(entry, ChatEntry::User(text) if text == "Follow up after reconnect")));
        } else {
            pump(&mut app, |app| {
                app.agent.acp.client.is_some() && app.agent.acp.phase == AcpPhase::Idle
            });
            assert_eq!(app.agent.acp.draft, "Follow up after reconnect");
            assert!(
                !has_answer(&app, "waiting on"),
                "a fresh chat must not inherit the old transcript"
            );
        }
    }
}

fn completed_answer(app: &App, answer: &str) -> bool {
    has_answer(app, answer) && app.agent.acp.phase == AcpPhase::Idle
}
