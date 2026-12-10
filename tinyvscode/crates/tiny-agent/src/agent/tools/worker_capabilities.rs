//! One immutable policy for worker discovery and execution. Parent history grants no tools.
use anyhow::{Result, ensure};
use serde_json::{Value, json};

use super::{Catalog, ToolCall, ToolScope, a2a_tool, facade, memory_tool};

#[derive(Clone, Copy)]
pub(in crate::agent) enum WorkerCapabilities {
    Context,
    Research,
    Worktree,
}

impl WorkerCapabilities {
    pub(in crate::agent) fn definitions(
        self,
        scope: &ToolScope,
        trusted: bool,
        catalog: &Catalog,
    ) -> Vec<Value> {
        facade::definitions(scope, trusted, catalog)
            .into_iter()
            .filter_map(|mut definition| {
                let name = definition["function"]["name"].as_str()?;
                let actions: Option<&[&str]> = match (self, name) {
                    (Self::Context, _) => return None,
                    (Self::Research, "search") => Some(if catalog.editor_offers("ocr") {
                        &["read", "search", "context", "ocr"]
                    } else {
                        &["read", "search", "context"]
                    }),
                    (Self::Worktree, "search") => Some(&["read", "search", "context"]),
                    (Self::Research, "lsp") | (Self::Worktree, "edit") => None,
                    (_, "memory") => Some(&["search", "list"]),
                    (_, "a2a") => Some(&["peers", "inbox", "tasks"]),
                    _ => return None,
                };
                let name = name.to_owned();
                let schema = &mut definition["function"]["parameters"];
                if let Some(actions) = actions {
                    schema["properties"]["action"]["enum"] = json!(actions);
                }
                if name == "a2a" {
                    let props = schema["properties"].as_object_mut()?;
                    for key in [
                        "status", "task", "paths", "tasks", "owner", "to", "kind", "summary",
                        "goals", "kpis",
                    ] {
                        props.remove(key);
                    }
                    props.insert("ack".into(), json!({"type":"boolean","enum":[false]}));
                    props.insert(
                        "taskAction".into(),
                        json!({"type":"string","enum":["status"]}),
                    );
                }
                Some(definition)
            })
            .collect()
    }

    /// Check the routed operation before hooks or any effect, including forged model calls.
    pub(super) fn authorize(self, call: &ToolCall<'_>) -> Result<()> {
        let allowed = match (self, call.name) {
            (Self::Context, _) => false,
            (_, "read" | "search" | "context")
            | (Self::Research, "lsp" | "ocr")
            | (Self::Worktree, "edit" | "write") => true,
            (_, "memory") => memory_tool::is_read_only(&call.args),
            (_, "a2a") => a2a_tool::is_read_only(&call.args),
            _ => false,
        };
        ensure!(
            allowed,
            "Tool `{}` is outside this worker's capability manifest",
            call.name
        );
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn advertised_actions_match_worker_authority_and_host_ocr_capability() {
        let scope = ToolScope {
            client_name: "fixture".into(),
            selected_skill: None,
            harness: Some(std::sync::Arc::new(crate::direct::HarnessConfig::default())),
            cwd: "/fixture".into(),
            socket: Some("fixture".into()),
            external: vec![],
            hot_mcp: std::collections::BTreeMap::default(),
            can_bash: true,
            permissions: std::sync::Arc::default(),
            host_request: Box::new(|_, _, _| anyhow::bail!("no effects")),
            update: Box::new(|_| Ok(())),
        };
        let mut catalog = Catalog::default();
        catalog.register_editor_offered(&json!({"tools":[{"name":"ocr"}]}));
        assert!(
            WorkerCapabilities::Context
                .definitions(&scope, true, &catalog)
                .is_empty()
        );
        for (mode, forbidden) in [
            (WorkerCapabilities::Research, "edit"),
            (WorkerCapabilities::Worktree, "lsp"),
        ] {
            let definitions = mode.definitions(&scope, true, &catalog);
            let names: Vec<_> = definitions
                .iter()
                .map(|d| d["function"]["name"].as_str().unwrap())
                .collect();
            for denied in [forbidden, "bash", "swarm", "mcp", "skill", "plan", "debug"] {
                assert!(!names.contains(&denied));
            }
            let memory = definitions
                .iter()
                .find(|d| d["function"]["name"] == "memory")
                .unwrap();
            assert_eq!(
                memory["function"]["parameters"]["properties"]["action"]["enum"],
                json!(["search", "list"])
            );
            let search = definitions
                .iter()
                .find(|d| d["function"]["name"] == "search")
                .unwrap();
            let actions = search["function"]["parameters"]["properties"]["action"]["enum"]
                .as_array()
                .unwrap();
            assert_eq!(
                actions.contains(&json!("ocr")),
                matches!(mode, WorkerCapabilities::Research)
            );
        }
    }

    #[test]
    fn worker_policy_blocks_forged_writes_and_cross_checkout_operations() {
        let call = |name, args| ToolCall {
            id: "fixture",
            name,
            args,
        };
        for name in ["bash", "swarm", "debug", "mcp", "activate_skill"] {
            assert!(
                WorkerCapabilities::Research
                    .authorize(&call(name, json!({})))
                    .is_err()
            );
        }
        assert!(
            WorkerCapabilities::Research
                .authorize(&call("ocr", json!({})))
                .is_ok()
        );
        assert!(
            WorkerCapabilities::Worktree
                .authorize(&call("ocr", json!({})))
                .is_err()
        );
        assert!(
            WorkerCapabilities::Context
                .authorize(&call("read", json!({})))
                .is_err()
        );
        assert!(
            WorkerCapabilities::Research
                .authorize(&call("memory", json!({"action":"upsert"})))
                .is_err()
        );
        assert!(
            WorkerCapabilities::Research
                .authorize(&call("a2a", json!({"action":"inbox","ack":true})))
                .is_err()
        );
        assert!(
            WorkerCapabilities::Research
                .authorize(&call(
                    "a2a",
                    json!({"action":"tasks","taskAction":"status"})
                ))
                .is_ok()
        );
    }
}
