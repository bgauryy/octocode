//! ACP session configuration (`model` and `permission_mode`) and permission rule management.
use super::{Context, HarnessConfig, Host, Result, Session, Value, ensure, json};
use crate::direct::cache_policy::{self, CachePolicy};
use crate::direct::history::History;
use crate::direct::permissions::{CONFIG_ID, PermissionMode};

impl HarnessConfig {
    pub(super) fn session_options(
        &self,
        current_model: &str,
        mode: PermissionMode,
        cache_policy: CachePolicy,
    ) -> Value {
        let options: Vec<_> = self
            .models
            .iter()
            .map(|id| json!({"value":id,"name":id}))
            .collect();
        json!([
            {
                "id": "model",
                "category": "model",
                "name": "Model",
                "type": "select",
                "currentValue": current_model,
                "options": options
            },
            mode.config_option(),
            cache_policy.config_option(),
        ])
    }
}

fn persist_permissions(
    journal: &History,
    id: &str,
    session: &mut Session,
    pending: bool,
) -> Result<()> {
    let receipt = session
        .permissions
        .lock()
        .expect("session permissions mutex")
        .receipt();
    session.history.push(receipt);
    if let Err(err) = journal.write(id, &session.cwd, &session.history, pending, &session.model) {
        session.history.pop();
        return Err(err.context("Could not save session permission policy"));
    }
    Ok(())
}

impl Host {
    pub(super) fn set_config_option(&mut self, id: &str, params: &Value) -> Result<Value> {
        if params["configId"] == CONFIG_ID {
            return self.set_permission_mode(id, params);
        }
        if params["configId"] == cache_policy::CONFIG_ID {
            return self.set_cache_policy(id, params);
        }
        ensure!(params["configId"] == "model", "Unknown session option");
        let next = params["value"].as_str().context("Expected a model ID")?;
        ensure!(
            self.harness.models.iter().any(|id| id == next),
            "Model is outside this profile"
        );
        let session = self.sessions.get_mut(id).context("Unknown session")?;
        ensure!(session.pending.is_none(), "Session has an active turn");
        let _lock = self.journal.lock(id)?;
        let pending = self.journal.unchanged(
            id,
            &session.cwd,
            session.history.len(),
            &session.model,
            &self.harness.default_model,
        )?;
        if session.model != next {
            self.journal
                .write(id, &session.cwd, &session.history, pending, next)?;
            next.clone_into(&mut session.model);
            self.pinned_hot_mcp.remove(id);
        }
        let mode = session
            .permissions
            .lock()
            .expect("session permissions mutex")
            .mode();
        let cache_policy = session.cache_policy;
        Ok(json!({"configOptions":self.harness.session_options(next, mode, cache_policy)}))
    }

    fn set_permission_mode(&mut self, id: &str, params: &Value) -> Result<Value> {
        let next_mode = PermissionMode::parse(
            params["value"]
                .as_str()
                .context("Expected a permission mode")?,
        )?;
        let session = self.sessions.get_mut(id).context("Unknown session")?;
        ensure!(session.pending.is_none(), "Session has an active turn");
        let _lock = self.journal.lock(id)?;
        let pending = self.journal.unchanged(
            id,
            &session.cwd,
            session.history.len(),
            &session.model,
            &self.harness.default_model,
        )?;
        let previous = session
            .permissions
            .lock()
            .expect("session permissions mutex")
            .mode();
        if previous != next_mode {
            session
                .permissions
                .lock()
                .expect("session permissions mutex")
                .set_mode(next_mode);
            if let Err(err) = persist_permissions(&self.journal, id, session, pending) {
                session
                    .permissions
                    .lock()
                    .expect("session permissions mutex")
                    .set_mode(previous);
                return Err(err);
            }
        }
        let model = session.model.clone();
        let cache_policy = session.cache_policy;
        Ok(json!({
            "configOptions": self.harness.session_options(&model, next_mode, cache_policy)
        }))
    }

    fn set_cache_policy(&mut self, id: &str, params: &Value) -> Result<Value> {
        let next_policy = CachePolicy::parse(
            params["value"]
                .as_str()
                .context("Expected a cache_policy value")?,
        )?;
        let session = self.sessions.get_mut(id).context("Unknown session")?;
        ensure!(session.pending.is_none(), "Session has an active turn");
        let _lock = self.journal.lock(id)?;
        let pending = self.journal.unchanged(
            id,
            &session.cwd,
            session.history.len(),
            &session.model,
            &self.harness.default_model,
        )?;
        if session.cache_policy != next_policy {
            let previous = session.cache_policy;
            session.cache_policy = next_policy;
            session.history.push(next_policy.receipt());
            if let Err(err) =
                self.journal
                    .write(id, &session.cwd, &session.history, pending, &session.model)
            {
                session.history.pop();
                session.cache_policy = previous;
                return Err(err.context("Could not save session cache policy"));
            }
        }
        let model = session.model.clone();
        let mode = session
            .permissions
            .lock()
            .expect("session permissions mutex")
            .mode();
        Ok(json!({
            "configOptions": self.harness.session_options(&model, mode, next_policy)
        }))
    }

    pub(super) fn manage_permissions(&mut self, id: &str, params: &Value) -> Result<Value> {
        self.binding.check()?;
        let session = self.sessions.get_mut(id).context("Unknown session")?;
        let action = params["action"].as_str().unwrap_or("get");
        if action == "get" {
            let mut snap = session
                .permissions
                .lock()
                .expect("session permissions mutex")
                .snapshot();
            snap["sessionId"] = json!(id);
            return Ok(snap);
        }
        ensure!(session.pending.is_none(), "Session has an active turn");
        let _lock = self.journal.lock(id)?;
        let pending = self.journal.unchanged(
            id,
            &session.cwd,
            session.history.len(),
            &session.model,
            &self.harness.default_model,
        )?;
        let backup = session
            .permissions
            .lock()
            .expect("session permissions mutex")
            .clone();
        {
            let mut perms = session
                .permissions
                .lock()
                .expect("session permissions mutex");
            match action {
                "set_mode" => {
                    let mode = PermissionMode::parse(
                        params["mode"]
                            .as_str()
                            .context("Expected `mode` for set_mode")?,
                    )?;
                    perms.set_mode(mode);
                }
                "clear" => perms.clear_rules(),
                "allow_glob" => perms.allow_glob(
                    params["glob"]
                        .as_str()
                        .context("Expected `glob` pattern for allow_glob")?,
                )?,
                "deny_glob" => perms.deny_glob(
                    params["glob"]
                        .as_str()
                        .context("Expected `glob` pattern for deny_glob")?,
                )?,
                "guard_glob" => perms.guard_glob(
                    params["glob"]
                        .as_str()
                        .context("Expected `glob` pattern for guard_glob")?,
                )?,
                other => anyhow::bail!("Unknown permission action `{other}`"),
            }
        }
        if let Err(err) = persist_permissions(&self.journal, id, session, pending) {
            *session
                .permissions
                .lock()
                .expect("session permissions mutex") = backup;
            return Err(err);
        }
        let mut snap = session
            .permissions
            .lock()
            .expect("session permissions mutex")
            .snapshot();
        snap["sessionId"] = json!(id);
        Ok(snap)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::direct::{binding::Binding, history::History, server::Session};
    use std::{collections::BTreeMap, sync::Arc};

    #[test]
    fn config_options_and_permissions_endpoint_persist_and_restore_across_reload() {
        let scratch = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../../.octocode/tmp/tiny-direct-tests");
        std::fs::create_dir_all(&scratch).unwrap();
        let dir = tempfile::tempdir_in(scratch).unwrap();
        let (journal, binding) =
            Binding::prepare(&History(dir.path().to_owned()), None, || Ok(None)).unwrap();
        journal.write("direct-1", "/ws", &[], false, "m1").unwrap();
        let (tx, _rx) = std::sync::mpsc::sync_channel(1);
        let mut host = Host {
            harness: Arc::new(HarnessConfig {
                anthropic_cache_one_hour: false,
                http_servers: vec![],
                default_model: "m1".into(),
                models: vec!["m1".into(), "m2".into()],
                personal_home: dir.path().to_owned(),
                ..HarnessConfig::default()
            }),
            wire: crate::direct::Wire::OpenAiChat,
            base_url: "http://127.0.0.1".into(),
            secret: None,
            sessions: BTreeMap::new(),
            events: tx,
            initialized: true,
            journal,
            scanned_cold: false,
            binding,
            approved_mcp: vec![],
            workspace_connector: None,
            terminal_capability: false,
            next_request: 0,
            tool_requests: BTreeMap::new(),
            pinned_hot_mcp: BTreeMap::new(),
            aux_turns: BTreeMap::new(),
        };
        host.sessions.insert(
            "direct-1".into(),
            Session {
                model: "m1".into(),
                cwd: "/ws".into(),
                history: vec![],
                pending: None,
                external: vec![],
                permissions: Arc::default(),
                cache_policy: CachePolicy::Short,
            },
        );
        let updated = host
            .set_config_option(
                "direct-1",
                &json!({"configId": "permission_mode", "value": "read_only"}),
            )
            .unwrap();
        assert_eq!(updated["configOptions"][1]["currentValue"], "read_only");

        let with_glob = host
            .manage_permissions(
                "direct-1",
                &json!({"action": "allow_glob", "glob": "src/**/*.rs"}),
            )
            .unwrap();
        assert_eq!(with_glob["allowGlobs"], json!(["src/**/*.rs"]));

        let (reloaded, _, _) = host.journal.load("direct-1", "/ws").unwrap();
        let restored = crate::direct::permissions::SessionPermissions::restore(&reloaded);
        assert_eq!(restored.mode(), PermissionMode::ReadOnly);
        assert_eq!(restored.snapshot()["allowGlobs"], json!(["src/**/*.rs"]));

        // Changing permissions or cache_policy on an interrupted (`pending = true`) chat must preserve `pending`!
        let crash_rows = vec![crate::direct::Message::User("Interrupted turn".into())];
        host.journal
            .write("direct-crash", "/ws", &crash_rows, true, "m1")
            .unwrap();
        host.sessions.insert(
            "direct-crash".into(),
            Session {
                model: "m1".into(),
                cwd: "/ws".into(),
                history: crash_rows,
                pending: None,
                external: vec![],
                permissions: Arc::default(),
                cache_policy: CachePolicy::Short,
            },
        );
        host.pinned_hot_mcp
            .insert("direct-crash".into(), BTreeMap::from([("rev".into(), 1)]));
        host.set_config_option(
            "direct-crash",
            &json!({"configId": "permission_mode", "value": "read_only"}),
        )
        .unwrap();
        host.set_config_option(
            "direct-crash",
            &json!({"configId": "cache_policy", "value": "hybrid"}),
        )
        .unwrap();
        host.set_config_option("direct-crash", &json!({"configId": "model", "value": "m2"}))
            .unwrap();
        assert!(!host.pinned_hot_mcp.contains_key("direct-crash"));
        let (_, still_pending, saved_model) = host.journal.load("direct-crash", "/ws").unwrap();
        assert!(still_pending);
        assert_eq!(saved_model.as_deref(), Some("m2"));
    }
}
