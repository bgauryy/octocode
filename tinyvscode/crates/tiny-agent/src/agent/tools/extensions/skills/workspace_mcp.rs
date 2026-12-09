//! Exports workspace-local skills to agents attached to the editor's trusted MCP socket.
use std::{
    io::BufReader,
    path::{Path, PathBuf},
};

use anyhow::{Context, Result, ensure};
use serde_json::{Map, Value, json};

use crate::{
    LocalStream,
    mcp::{negotiate, version},
    rpc::{self, Incoming, RpcError},
    tools::error_result,
};

use super::{from_roots, workspace_roots};
use crate::direct::workspace_tools::extensions::skill_definition;

/// Serves metadata from the pinned workspace and asks its editor before opening a skill file.
pub fn serve_workspace_skills(socket: &Path) -> Result<()> {
    ensure!(
        socket.is_absolute(),
        "TINYEDITOR_SOCKET must name an absolute editor endpoint"
    );
    let mut server = WorkspaceSkills {
        socket: socket.to_owned(),
        root: None,
    };
    let mut input = std::io::stdin().lock();
    let mut output = std::io::stdout().lock();
    while let Some(line) = rpc::read_line(&mut input)? {
        if let Some(reply) = server.answer(rpc::parse(&line)) {
            rpc::write_message(&mut output, &reply)?;
        }
    }
    Ok(())
}

const NAMES: [&str; 3] = ["list_skills", "activate_skill", "read_skill_file"];

struct WorkspaceSkills {
    socket: PathBuf,
    root: Option<PathBuf>,
}

impl WorkspaceSkills {
    fn answer(&mut self, message: Incoming) -> Option<Value> {
        let (id, method, params) = match message {
            Incoming::Request { id, method, params } => (id, method, params),
            Incoming::Invalid { id, error } => return Some(rpc::error_response(id, &error)),
            _ => return None,
        };
        let params = match rpc::params_object(params.as_ref()) {
            Ok(params) => params,
            Err(error) => return Some(rpc::error_response(id, &error)),
        };
        let modern = match version::mode(&id, &method, &params) {
            Ok(modern) => modern,
            Err(reply) => return Some(reply),
        };
        let capabilities = json!({"tools":{"listChanged":false}});
        let info = json!({"name":"tinyeditor-skills","version":env!("CARGO_PKG_VERSION")});
        let mut result = match method.as_str() {
            "initialize" => json!({
                "protocolVersion":negotiate(params.get("protocolVersion").and_then(Value::as_str)),
                "capabilities":capabilities,"serverInfo":info
            }),
            "server/discover" => json!({
                "supportedVersions":version::versions(),"capabilities":capabilities,
                "cacheScope":"private","ttlMs":0,
                "_meta":{"io.modelcontextprotocol/serverInfo":info}
            }),
            "ping" | "logging/setLevel" => json!({}),
            "resources/list" => json!({ "resources": [] }),
            "resources/templates/list" => json!({ "resourceTemplates": [] }),
            "prompts/list" => json!({ "prompts": [] }),
            "completion/complete" => json!({ "completion": { "values": [], "hasMore": false } }),
            "tools/list" => json!({"tools":NAMES.map(|name| {
                let mut entry = skill_definition(name).expect("listed skill tool");
                entry["inputSchema"] = entry["parameters"].take();
                entry.as_object_mut().expect("tool schema object").remove("parameters");
                entry
            })}),
            "tools/call" => self
                .call(&params)
                .unwrap_or_else(|error| error_result(&error.to_string())),
            _ => {
                return Some(rpc::error_response(
                    id,
                    &RpcError::new(rpc::METHOD_NOT_FOUND, "Unknown skill method"),
                ));
            }
        };
        if modern {
            result["resultType"] = json!("complete");
        }
        Some(rpc::response(id, result))
    }

    fn call(&mut self, params: &Map<String, Value>) -> Result<Value> {
        let name = params
            .get("name")
            .and_then(Value::as_str)
            .context("Missing skill tool name")?;
        let schema = skill_definition(name).context("Unknown skill tool")?;
        let args = params
            .get("arguments")
            .cloned()
            .unwrap_or_else(|| json!({}));
        crate::tools::validate(&schema["parameters"], &args, "arguments")
            .map_err(anyhow::Error::msg)?;
        let mut editor = BufReader::new(
            LocalStream::connect(&self.socket)
                .context("Open the workspace in Tinyeditor to use its skills")?,
        );
        let root = self.trusted_root(&mut editor)?;
        let id = args["id"].as_str();
        if let Some(id) = id {
            let origin = id.split_once('/').map(|(origin, _)| origin);
            ensure!(
                workspace_roots(&root)
                    .iter()
                    .any(|(label, ..)| Some(*label) == origin),
                "The attached skills server serves workspace origins only"
            );
            let target = args["path"]
                .as_str()
                .map_or_else(|| id.to_owned(), |path| format!("{id} / {path}"));
            authorize(&mut editor, &target)?;
            ensure!(
                root == self.trusted_root(&mut editor)?,
                "Workspace changed during skill approval"
            );
        }
        let result = from_roots(workspace_roots(&root), id, name != "list_skills", &args)?;
        Ok(json!({"content":[{"type":"text","text":result.to_string()}]}))
    }

    fn trusted_root(&mut self, editor: &mut BufReader<LocalStream>) -> Result<PathBuf> {
        let context = editor_tool(editor, "context", &json!({}))?;
        let root = PathBuf::from(
            context["root"]
                .as_str()
                .context("Missing editor workspace")?,
        );
        ensure!(
            context["restricted"] == false && root.is_absolute(),
            "A matching trusted workspace is required"
        );
        let root = root.canonicalize()?;
        ensure!(
            self.root.as_ref().is_none_or(|pinned| *pinned == root),
            "The workspace attached to this skills server has changed"
        );
        self.root.get_or_insert_with(|| root.clone());
        Ok(root)
    }
}

fn authorize(editor: &mut BufReader<LocalStream>, target: &str) -> Result<()> {
    let choice = editor_rpc(
        editor,
        crate::mcp::SYSTEM_NOTIFY_METHOD,
        &json!({
            "title":"Workspace skill access",
            "body":target,
            "buttons":[{"id":"allow","label":"Allow once"},{"id":"deny","label":"Deny"}]
        }),
    )?;
    ensure!(
        choice["button"] == "allow",
        "The user did not approve workspace skill access"
    );
    Ok(())
}

fn editor_tool(
    editor: &mut BufReader<LocalStream>,
    tool: &str,
    arguments: &Value,
) -> Result<Value> {
    editor_rpc(
        editor,
        "tools/call",
        &json!({"name":tool,"arguments":arguments}),
    )
}

fn editor_rpc(editor: &mut BufReader<LocalStream>, method: &str, params: &Value) -> Result<Value> {
    let id = json!("tinyeditor-skills");
    rpc::write_message(
        editor.get_mut(),
        &json!({"jsonrpc":"2.0","id":id,"method":method,"params":params}),
    )?;
    let frame = rpc::read_line(editor)?.context("The workspace editor disconnected")?;
    let response: Value = serde_json::from_str(&frame)?;
    ensure!(
        response["id"] == id && response["result"]["isError"] == false,
        "The workspace editor did not authorize access"
    );
    let text = response["result"]["content"][0]["text"]
        .as_str()
        .context("No response from the workspace editor")?;
    Ok(serde_json::from_str(text)?)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::LocalListener;

    fn call_with_editor(
        root: &Path,
        name: &str,
        args: &Value,
        restricted: bool,
        approval: Option<&'static str>,
    ) -> Result<Value> {
        let socket = root.join("test-editor");
        let listener = LocalListener::bind_loopback_token(&socket).unwrap();
        let workspace = root.to_owned();
        let editor = std::thread::spawn(move || {
            let mut stream = BufReader::new(listener.accept().unwrap());
            let expected: &[_] = match approval {
                Some("allow") => &["context", "notify", "context"],
                Some(_) => &["context", "notify"],
                None => &["context"],
            };
            for expected_tool in expected {
                let frame = rpc::read_line(&mut stream).unwrap().unwrap();
                let frame: Value = serde_json::from_str(&frame).unwrap();
                if *expected_tool == "context" {
                    assert_eq!(frame["method"], "tools/call");
                    assert_eq!(frame["params"]["name"], "context");
                } else {
                    assert_eq!(frame["method"], crate::mcp::SYSTEM_NOTIFY_METHOD);
                }
                let response = if *expected_tool == "context" {
                    json!({"root":workspace,"restricted":restricted})
                } else {
                    json!({"button":approval})
                };
                let reply = rpc::response(
                    frame["id"].clone(),
                    json!({"isError":false,"content":[{"type":"text","text":response.to_string()}]}),
                );
                rpc::write_message(stream.get_mut(), &reply).unwrap();
            }
            assert!(rpc::read_line(&mut stream).unwrap().is_none());
        });
        let mut server = WorkspaceSkills { socket, root: None };
        let result = server.call(
            json!({"name": name, "arguments": args})
                .as_object()
                .unwrap(),
        );
        editor.join().unwrap();
        result
    }

    #[test]
    fn the_generic_mcp_sidecar_lists_metadata_and_checks_live_trust_and_consent() {
        let scratch =
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../.octocode/tmp/tiny-direct-tests");
        std::fs::create_dir_all(&scratch).unwrap();
        let dir = tempfile::tempdir_in(scratch).unwrap();
        let root = dir.path().canonicalize().unwrap();
        let bundle = root.join(".agent/skills/qa");
        std::fs::create_dir_all(&bundle).unwrap();
        std::fs::write(
            bundle.join("SKILL.md"),
            "---\nname: qa\ndescription: Review release quality\n---\nApproved descriptor body",
        )
        .unwrap();
        std::fs::write(bundle.join("note.txt"), "Approved supporting file").unwrap();
        let list = call_with_editor(&root, "list_skills", &json!({}), false, None)
            .unwrap()
            .to_string();
        assert!(list.contains("workspace-agent/qa"));
        assert!(!list.contains("Approved descriptor body"));
        assert!(call_with_editor(&root, "list_skills", &json!({}), true, None).is_err());
        let args = json!({"id":"workspace-agent/qa"});
        assert!(
            call_with_editor(&root, "activate_skill", &args, false, Some("dismissed")).is_err()
        );
        let descriptor =
            call_with_editor(&root, "activate_skill", &args, false, Some("allow")).unwrap();
        assert!(descriptor.to_string().contains("Approved descriptor body"));
        let file = call_with_editor(
            &root,
            "read_skill_file",
            &json!({"id":"workspace-agent/qa","path":"note.txt"}),
            false,
            Some("allow"),
        )
        .unwrap();
        assert!(file.to_string().contains("Approved supporting file"));
        assert!(
            call_with_editor(
                &root,
                "activate_skill",
                &json!({"id":"personal/qa"}),
                false,
                None
            )
            .is_err()
        );
    }
}
