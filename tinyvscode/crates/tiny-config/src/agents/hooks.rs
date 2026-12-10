//! Personal API-profile hooks executed by the existing pure Wasm evaluator.
use std::path::{Component, Path};

use anyhow::{Result, ensure};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum HookEvent {
    BeforeTool,
    AfterTool,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct WasmHook {
    pub event: HookEvent,
    /// Installed plugin ID; absent means the workspace.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub plugin: Option<String>,
    /// Workspace-relative module; resolved by the host's confined file resolver.
    pub wasm_path: String,
    /// Exact routed tool names. Empty means all model tool calls.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tools: Vec<String>,
}

impl WasmHook {
    pub fn validate(&self) -> Result<()> {
        if let Some(id) = &self.plugin {
            ensure!(
                !id.is_empty()
                    && id
                        .bytes()
                        .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_')),
                "hook plugin must be an installed plugin ID"
            );
        }
        let path = Path::new(&self.wasm_path);
        ensure!(
            !self.wasm_path.trim().is_empty()
                && path
                    .components()
                    .all(|part| matches!(part, Component::Normal(_)))
                && path.extension().is_some_and(|ext| ext == "wasm"),
            "hook wasm_path must be a workspace-relative .wasm path without parent traversal"
        );
        ensure!(
            self.tools
                .iter()
                .all(|name| !name.is_empty() && name.trim() == name),
            "hook tools must contain non-empty exact tool names"
        );
        Ok(())
    }

    pub fn matches(&self, tool: &str) -> bool {
        self.tools.is_empty() || self.tools.iter().any(|name| name == tool)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn installed_plugin_hook_round_trips_and_rejects_escape_ids() {
        let input = serde_json::json!({"event":"before-tool", "plugin":"policy", "wasm_path":"hooks/check.wasm", "tools":["write"]});
        let hook: WasmHook = serde_json::from_value(input.clone()).unwrap();
        hook.validate().unwrap();
        assert_eq!(serde_json::to_value(&hook).unwrap(), input);
        let mut escaped = input;
        escaped["plugin"] = serde_json::json!("../policy");
        assert!(
            serde_json::from_value::<WasmHook>(escaped)
                .unwrap()
                .validate()
                .is_err()
        );
    }

    #[test]
    fn wasm_hooks_validate_paths_events_and_exact_filters() {
        let mut hook = WasmHook {
            event: HookEvent::BeforeTool,
            plugin: None,
            wasm_path: "hooks/check.wasm".into(),
            tools: vec![],
        };
        assert!(hook.validate().is_ok());
        assert!(hook.matches("anything"));
        hook.tools = vec!["write".into()];
        assert!(hook.matches("write"));
        assert!(!hook.matches("edit"));
        for path in ["../check.wasm", "/check.wasm", "check.js", ""] {
            hook.wasm_path = path.into();
            assert!(hook.validate().is_err(), "{path}");
        }
        assert!(
            serde_json::from_str::<WasmHook>(r#"{"event":"on-start","wasm_path":"check.wasm"}"#)
                .is_err()
        );
        hook.wasm_path = "check.wasm".into();
        let profile = crate::AgentProfile {
            kind: crate::AgentKind::Terminal,
            hooks: vec![hook],
            ..Default::default()
        };
        assert!(
            profile
                .validate()
                .unwrap_err()
                .to_string()
                .contains("API profiles")
        );
    }
}
