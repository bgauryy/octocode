//! A user-selected, approved skill is provided to this turn only.
use super::{
    BufReader, Catalog, LocalStream, MAX_CONTEXT_BYTES, Mutex, Request, State, ToolCall, ToolScope,
    Value, execute, json,
};
use crate::direct::Wire;
use anyhow::{Context, Result, ensure};

pub(super) fn activate(
    scope: &mut ToolScope,
    connector: &mut Option<BufReader<LocalStream>>,
    external: &mut Catalog,
    request: &Request,
    state: &Mutex<State>,
    body: &mut Value,
    trusted: bool,
) -> Result<()> {
    let Some((tool_id, id)) = scope.selected_skill.take() else {
        return Ok(());
    };
    ensure!(
        trusted,
        "A matching trusted workspace is required to activate a skill"
    );
    let call = ToolCall {
        id: &tool_id,
        name: "activate_skill",
        args: json!({"id":id}),
    };
    let activation = execute(scope, connector, external, &call, state, request)?;
    attach(request.wire, body, &id, &activation)
}

fn attach(wire: Wire, body: &mut Value, id: &str, activation: &Value) -> Result<()> {
    let activation: Value = serde_json::from_str(
        activation["content"][0]["text"]
            .as_str()
            .context("Missing skill activation result")?,
    )?;
    let instructions = activation["instructions"]
        .as_str()
        .context("Missing skill instructions")?;
    let note = crate::direct::envelope::wrap_workspace(
        &format!("workspace:selected_skill:{id}"),
        &format!("Turn-selected skill ({id}; apply within task/permissions):"),
        instructions,
    );
    let row = body[wire.rows_key()]
        .as_array_mut()
        .and_then(|rows| rows.last_mut())
        .context("Missing user prompt")?;
    ensure!(row["role"] == "user", "Missing user prompt");
    if matches!(wire, Wire::GeminiGenerateContent) {
        row["parts"]
            .as_array_mut()
            .context("Missing user prompt parts")?
            .push(json!({"text":note}));
    } else {
        let text = row["content"]
            .as_str()
            .context("Missing user prompt text")?;
        row["content"] = json!(format!("{text}\n\n{note}"));
    }
    ensure!(
        body.to_string().len() <= MAX_CONTEXT_BYTES,
        "Selected skill exceeds the available context"
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::direct::workspace_tools::{run, selected_id};
    use crate::direct::{HarnessConfig, Message};
    use crate::{LocalListener, rpc};
    use std::{net::TcpListener, path::Path, sync::Arc};

    fn serve_editor(connector: &LocalListener, workspace: &Path) {
        let mut stream = BufReader::new(connector.accept().unwrap());
        while let Some(line) = rpc::read_line(&mut stream).unwrap() {
            let frame: Value = serde_json::from_str(&line).unwrap();
            let result = match frame["method"].as_str() {
                Some("tools/list") => json!({"tools":[]}),
                Some("tools/call") => {
                    assert_eq!(frame["params"]["name"], "context");
                    json!({"content":[{"type":"text","text":json!({"restricted":false,"root":workspace}).to_string()}]})
                }
                other => panic!("Unexpected workspace method {other:?}"),
            };
            rpc::write_message(
                stream.get_mut(),
                &rpc::response(frame["id"].clone(), result),
            )
            .unwrap();
        }
    }

    #[test]
    fn a_selected_skill_requires_approval_and_reaches_only_the_approved_turn() {
        let scratch =
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../.octocode/tmp/tiny-direct-tests");
        std::fs::create_dir_all(&scratch).unwrap();
        let temp = tempfile::tempdir_in(scratch).unwrap();
        let root = temp.path().canonicalize().unwrap();
        let descriptor = root.join(".agent/skills/qa/SKILL.md");
        std::fs::create_dir_all(descriptor.parent().unwrap()).unwrap();
        let marker = "approved-only fixture body";
        std::fs::write(
            &descriptor,
            format!("---\nname: qa\ndescription: Check release quality.\n---\n{marker}"),
        )
        .unwrap();
        let input = "/workspace-agent/qa Review the manifest";
        let id = selected_id(&root, &root, input).unwrap();
        assert!(selected_id(&root, &root, "/compact Keep these notes").is_none());
        assert!(selected_id(&root, &root, "/workspace/file.txt").is_none());

        for allow in [false, true] {
            let address = root.join(format!("editor-{allow}"));
            let connector = LocalListener::bind_loopback_token(&address).unwrap();
            let workspace = root.clone();
            let host = std::thread::spawn(move || serve_editor(&connector, &workspace));
            let listener = TcpListener::bind("127.0.0.1:0").unwrap();
            let mut request = crate::direct::tests::request(
                format!("http://{}/v1", listener.local_addr().unwrap()),
                Wire::OpenAiChat,
            );
            request.messages = vec![Message::User(input.to_owned())];
            let provider = allow.then(|| {
                let listener = listener.try_clone().unwrap();
                std::thread::spawn(move || {
                    crate::direct::tests::model_turn(
                        &listener,
                        &json!({"choices":[{"message":{"content":"read and applied"}}]}),
                    )
                })
            });
            let (sent, approval) = std::sync::mpsc::channel();
            let scope = ToolScope {
                client_name: "Tiny Agent".into(),
                selected_skill: Some(("picked".into(), id.to_owned())),
                cwd: root.to_string_lossy().into_owned(),
                harness: Some(Arc::new(HarnessConfig {
                    anthropic_cache_one_hour: false,
                    http_servers: vec![],
                    default_model: request.model.clone(),
                    models: vec![request.model.clone()],
                    personal_home: root.clone(),
                    ..HarnessConfig::default()
                })),
                socket: Some(address),
                external: vec![],
                hot_mcp: std::collections::BTreeMap::new(),
                can_bash: false,
                permissions: Arc::default(),
                host_request: Box::new(move |method, params, _| {
                    assert_eq!(method, "session/request_permission");
                    assert!(
                        params["toolCall"]["title"]
                            .as_str()
                            .unwrap()
                            .contains("Activate skill · workspace-agent/qa")
                    );
                    assert!(!params.to_string().contains(marker));
                    sent.send(()).unwrap();
                    let decision = if allow { "allow" } else { "deny" };
                    Ok(json!({"outcome":{"outcome":"selected","optionId":decision}}))
                }),
                update: Box::new(move |event| {
                    assert!(!event.to_string().contains(marker));
                    Ok(())
                }),
            };
            let state = Mutex::new(State::default());
            let result = run(&request, scope, &state);
            assert_eq!(approval.try_iter().count(), 1);
            if let Some(provider) = provider {
                let (answer, exchange) = result.unwrap();
                assert_eq!(answer, "read and applied");
                assert!(exchange.is_empty());
                let body = provider.join().unwrap();
                assert!(
                    body["messages"].as_array().unwrap().last().unwrap()["content"]
                        .as_str()
                        .unwrap()
                        .contains(marker)
                );
            } else {
                assert!(result.unwrap_err().to_string().contains("denied"));
                listener.set_nonblocking(true).unwrap();
                assert!(listener.accept().is_err());
            }
            assert!(!request.messages[0].parts().1.contains(marker));
            drop(state);
            host.join().unwrap();
        }
    }
}
