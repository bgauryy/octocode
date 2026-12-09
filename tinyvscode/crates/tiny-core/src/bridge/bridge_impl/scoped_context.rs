//! Worktree context scoping and shared repository `A2AHub` integration on [`Bridge`].
use std::path::Path;

use anyhow::{Result, bail};
use serde_json::{Map, Value, json};
use tiny_agent::a2a::{A2AHub, PeerContext};

use super::{Bridge, WorkspaceRoots};

pub(super) fn for_bridge(context: Value, bridge: &Bridge, client: &str) -> Value {
    let roots = bridge.roots_snapshot();
    let mut out = if bridge.worktree {
        for_worktree(context, &roots)
    } else {
        context
    };
    let restricted = out["restricted"] != false || roots.entries.iter().any(|r| r.restricted);
    if !restricted
        && let Some(primary) = roots.entries.first()
        && let Ok(hub) = A2AHub::open(&bridge.home, &primary.real_path)
    {
        let peer = PeerContext {
            id: client,
            role: if bridge.worktree {
                "worktree-agent"
            } else {
                "mcp-client"
            },
            model: None,
            secret: None,
        };
        let _ = hub.touch_peer(&peer, None, None, None);
        if let Ok(digest) = hub.context_digest(client) {
            out["a2a"] = digest;
        }
    }
    out
}

pub(super) fn run_a2a(
    bridge: &Bridge,
    client: &str,
    arguments: &Map<String, Value>,
) -> Result<Value> {
    let roots = bridge.roots_snapshot();
    let Some(primary) = roots.entries.first() else {
        bail!("no workspace folder is open for `a2a`");
    };
    if roots.entries.iter().any(|r| r.restricted) {
        bail!("trust this workspace folder before using `a2a` coordination");
    }
    let hub = A2AHub::open(&bridge.home, &primary.real_path)?;
    let peer = PeerContext {
        id: client,
        role: if bridge.worktree {
            "worktree-agent"
        } else {
            "mcp-client"
        },
        model: None,
        secret: None,
    };
    hub.execute(&peer, &Value::Object(arguments.clone()))
}

fn for_worktree(mut context: Value, roots: &WorkspaceRoots) -> Value {
    let Some(primary) = roots.entries.first() else {
        return context;
    };
    let live_root = context["root"].as_str().map(Path::new);
    if live_root == Some(primary.path.as_path()) || live_root == Some(primary.real_path.as_path()) {
        return context;
    }
    let mut scoped = json!({
        "root": primary.real_path,
        "restricted": context["restricted"] != false || primary.restricted,
        "tabs": [],
        "terminals": [],
    });
    for shared_key in ["leases", "tasks"] {
        if let Some(val) = context.get_mut(shared_key).map(Value::take) {
            scoped[shared_key] = val;
        }
    }
    scoped
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bridge::roots::RootEntry;

    #[test]
    fn a_worktree_context_reports_its_own_scope_and_preserves_leases_and_restriction() {
        let entry = RootEntry {
            path: "/work/slot".into(),
            real_path: "/work/slot".into(),
            name: "slot".into(),
            restricted: false,
        };
        let roots = WorkspaceRoots {
            entries: vec![entry],
            exclude_globs: vec![],
        };
        let context = json!({
            "root": "/work/main",
            "restricted": false,
            "tabs": [{"path": "main.txt"}],
            "leases": [{"path": "src/api.rs", "owner": "lead", "expiresInSecs": 55}],
            "tasks": [{"name": "test", "command": "cargo test"}]
        });
        let scoped = for_worktree(context, &roots);
        assert_eq!(scoped["root"], "/work/slot");
        assert_eq!(scoped["restricted"], false);
        assert_eq!(scoped["tabs"], json!([]));
        assert_eq!(scoped["leases"].as_array().unwrap().len(), 1);
        assert_eq!(scoped["tasks"].as_array().unwrap().len(), 1);
        let restricted = for_worktree(json!({"root":"/work/main","restricted":true}), &roots);
        assert_eq!(restricted["restricted"], true);
    }
}
