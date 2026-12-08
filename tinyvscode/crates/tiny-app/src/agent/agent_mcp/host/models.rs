//! The session's acknowledged ACP selector is the source of truth for MCP.
use super::{Command, Host};
use serde_json::{Value, json};
use tiny_agent::acp::ModelOptions;

impl Host {
    pub(super) fn can_select_model(&self, id: &str) -> bool {
        self.models
            .as_ref()
            .is_some_and(|options| options.choices.iter().any(|(value, _)| value == id))
    }

    fn selection(&self, session: &str) -> Value {
        json!({"sessionId":session,"currentModel":self.models.as_ref().map(|options| &options.current)})
    }

    pub(super) fn session_models(&self, session: &str) -> Value {
        let choices: Vec<_> = self
            .models
            .iter()
            .flat_map(|options| &options.choices)
            .map(|(id, name)| json!({"id":id,"name":name}))
            .collect();
        let mut result = self.selection(session);
        result["supported"] = json!(!choices.is_empty());
        result["models"] = Value::Array(choices);
        result
    }

    pub(super) fn setting_model(&self, session: &str) -> bool {
        matches!(self.pending.as_ref().map(|p|&p.command), Some(Command::SetModel {session:id,..}) if id == session)
    }

    pub(super) fn model_update(
        &mut self,
        session: &str,
        mut options: Option<ModelOptions>,
        ack: bool,
    ) -> Option<Value> {
        if self.loaded.as_deref() != Some(session) {
            return None;
        }
        let configured = &self.settings.config.agent.profiles[&self.id].models;
        if let Some(options) = &mut options
            && !configured.is_empty()
        {
            let allowed: std::collections::HashSet<_> =
                configured.iter().map(String::as_str).collect();
            options
                .choices
                .retain(|(id, _)| allowed.contains(id.as_str()));
        }
        self.models = options;
        let pending = self.pending.as_ref()?;
        match &pending.command {
            Command::New | Command::Load(_) if !ack && pending.session_ready => {
                // ACP sends SessionReady followed by this initial status even when the agent
                // omitted configOptions. Return both before the caller can query the chat.
                let summary = self.selection(session);
                Some(self.pending.take()?.result(summary, &mut self.transcripts))
            }
            Command::SetModel { session: id, model } if ack && id == session => {
                if self
                    .models
                    .as_ref()
                    .is_none_or(|options| &options.current != model)
                {
                    return self.fail("The agent acknowledged a different or unavailable model. Check agent_session_models for its current selection.");
                }
                let report = self.selection(session);
                Some(self.pending.take()?.reply.send(report, false))
            }
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::agent::agent_mcp::host::{Pending, Reply};
    use std::sync::mpsc;
    use tiny_agent::acp::AcpEvent;

    fn host() -> (tempfile::TempDir, Host) {
        let base = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../../.octocode/tmp/tiny-model-tests");
        std::fs::create_dir_all(&base).unwrap();
        let dir = tempfile::tempdir_in(base).unwrap();
        let home = dir.path().to_owned();
        std::fs::write(
            home.join("config.toml"),
            r#"
[agent.pi_models]
enabled = false
[agent.profiles.test]
kind = "api"
wire = "openai-chat"
auth = "none"
base_url = "http://127.0.0.1:1234/v1"
models = ["one","two"]
default_model = "one"
"#,
        )
        .unwrap();
        let settings = tiny_config::PersonalSettings::load(&home).unwrap();
        let (tx, _) = mpsc::sync_channel(4);
        (
            dir,
            Host::new("test".into(), home.clone(), home, settings, tx),
        )
    }
    fn pending(command: Command) -> Pending {
        Pending {
            reply: Reply {
                id: json!(1),
                modern: false,
            },
            command,
            transcript: vec![],
            cancelled: false,
            permission: None,
            session_ready: false,
        }
    }
    fn options(id: &str) -> ModelOptions {
        ModelOptions {
            config_id: "model".into(),
            current: id.into(),
            choices: ["one", "two", "unconfigured"]
                .into_iter()
                .map(|m| (m.into(), m.into()))
                .collect(),
        }
    }

    #[test]
    fn new_chat_waits_for_its_own_initial_catalog_including_unsupported_selectors() {
        let (_dir, mut host) = host();
        host.loaded = Some("old".into());
        host.pending = Some(pending(Command::New));
        assert!(
            host.model_update("old", Some(options("two")), false)
                .is_none()
        );
        assert!(
            host.agent_event(AcpEvent::SessionReady {
                session_id: "new".into()
            })
            .is_none()
        );
        assert!(
            host.model_update("old", Some(options("one")), false)
                .is_none()
        );
        let reply = host.model_update("new", None, false).unwrap();
        let result = &reply["result"]["structuredContent"];
        assert_eq!(result["sessionId"], "new");
        assert_eq!(host.session_models("new")["supported"], false);
        assert!(result["currentModel"].is_null());
        assert!(!host.can_select_model("two"));
    }

    #[test]
    fn set_requires_session_scoped_ack_and_offers_only_bound_model_choices() {
        let (_dir, mut host) = host();
        host.loaded = Some("chat".into());
        let set = || {
            pending(Command::SetModel {
                session: "chat".into(),
                model: "two".into(),
            })
        };
        host.pending = Some(set());
        assert!(
            host.model_update("elsewhere", Some(options("two")), true)
                .is_none()
        );
        assert!(
            host.model_update("chat", Some(options("two")), false)
                .is_none()
        );
        let bad = host
            .model_update("chat", Some(options("one")), true)
            .unwrap();
        assert_eq!(bad["result"]["isError"], true);
        assert!(host.can_select_model("two"));
        assert!(!host.can_select_model("unconfigured"));
        host.pending = Some(set());
        let ok = host
            .model_update("chat", Some(options("two")), true)
            .unwrap();
        assert_eq!(ok["result"]["isError"], false);
        let got = &ok["result"]["structuredContent"];
        assert_eq!(got["currentModel"], "two");
        assert_eq!(
            host.session_models("chat")["models"]
                .as_array()
                .unwrap()
                .len(),
            2
        );
    }
}
