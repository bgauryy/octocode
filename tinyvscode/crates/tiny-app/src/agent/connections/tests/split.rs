use super::*;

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
    app.split_chat("beta");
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
            .push_entry(ChatEntry::Note(i.to_string()));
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
        has_answer(app, "alpha yes") && app.with_dock_chat(|app| has_answer(app, "beta no"))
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
    app.split_chat("beta");
    app.agent.acp.session_id = Some("shared".into());
    let alpha = app.begin_inline_review("alpha");
    let beta = app.with_dock_chat(|app| {
        app.agent.acp.session_id = Some("shared".into());
        app.begin_inline_review("beta")
    });
    app.agent.acp.session_id = Some("other-session".into());
    app.switch_workspace(tiny_config::WorkspaceSpec::SingleFolder(
        other.path().into(),
    ));
    assert!(beta.send(MultiBufferReview::new("beta", vec![])).is_ok());
    assert!(alpha.send(MultiBufferReview::new("alpha", vec![])).is_ok());
    assert!(app.active_inline_review().is_none());
    app.switch_workspace(tiny_config::WorkspaceSpec::SingleFolder(root.path().into()));
    assert!(app.active_inline_review().is_none());
    app.with_dock_chat(|app| {
        assert_eq!(app.active_inline_review().unwrap().client, "beta");
    });
    app.agent.acp.session_id = Some("shared".into());
    assert_eq!(app.active_inline_review().unwrap().client, "alpha");
}
