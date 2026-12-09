//! Scoped permission policy, structural + `globset` path rules, and journal-persisted session state.

mod scope;
pub(in crate::agent) use scope::PermissionScope;
pub use scope::is_sensitive_path;

use std::collections::BTreeSet;
use std::sync::Mutex;

use anyhow::{Context, Result, bail, ensure};
use globset::GlobSet;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::workspace_tools::{HostRequest, ensure_active};
use super::{Message, State};

pub(crate) use crate::rpc::PERMISSIONS_METHOD as METHOD;
pub(crate) const CONFIG_ID: &str = "permission_mode";
const RECEIPT_UPDATE: &str = "_tinyeditor/session_permissions";

/// Session-level execution policy mode.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PermissionMode {
    #[default]
    Prompt,
    AutoEdit,
    ReadOnly,
}

impl PermissionMode {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Prompt => "prompt",
            Self::AutoEdit => "auto_edit",
            Self::ReadOnly => "read_only",
        }
    }

    pub fn parse(raw: &str) -> Result<Self> {
        match raw {
            "prompt" => Ok(Self::Prompt),
            "auto_edit" => Ok(Self::AutoEdit),
            "read_only" => Ok(Self::ReadOnly),
            _ => bail!("Unknown permission mode `{raw}`; expected prompt, auto_edit, or read_only"),
        }
    }

    #[must_use]
    pub fn config_option(self) -> Value {
        json!({
            "id": CONFIG_ID,
            "category": "mode",
            "name": "Permissions",
            "type": "select",
            "currentValue": self.as_str(),
            "options": [
                {"value": "prompt", "name": "Ask before changes"},
                {"value": "auto_edit", "name": "Auto-allow workspace edits"},
                {"value": "read_only", "name": "Read-only (plan)"},
            ]
        })
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(in crate::agent) enum PolicyVerdict {
    Allow,
    Deny(String),
    Prompt,
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct PersistedPolicy {
    mode: PermissionMode,
    #[serde(default)]
    allow_globs: BTreeSet<String>,
    #[serde(default)]
    deny_globs: BTreeSet<String>,
    #[serde(default)]
    guard_globs: BTreeSet<String>,
}

/// Per-session permission policy state shared across turns of a single conversation.
#[derive(Clone, Debug, Default)]
pub struct SessionPermissions {
    mode: PermissionMode,
    allowed: BTreeSet<String>,
    denied: BTreeSet<String>,
    allow_globs: BTreeSet<String>,
    deny_globs: BTreeSet<String>,
    guard_globs: BTreeSet<String>,
    compiled_allow: Option<GlobSet>,
    compiled_deny: Option<GlobSet>,
    compiled_guard: Option<GlobSet>,
}

impl SessionPermissions {
    #[must_use]
    pub const fn mode(&self) -> PermissionMode {
        self.mode
    }

    pub fn set_mode(&mut self, mode: PermissionMode) {
        self.mode = mode;
    }

    pub fn allow_glob(&mut self, pattern: &str) -> Result<()> {
        let mut next = self.allow_globs.clone();
        next.insert(pattern.trim().to_owned());
        self.compiled_allow = Some(scope::compile_globs(&next.iter().collect::<Vec<_>>())?);
        self.allow_globs = next;
        Ok(())
    }

    pub fn deny_glob(&mut self, pattern: &str) -> Result<()> {
        let mut next = self.deny_globs.clone();
        next.insert(pattern.trim().to_owned());
        self.compiled_deny = Some(scope::compile_globs(&next.iter().collect::<Vec<_>>())?);
        self.deny_globs = next;
        Ok(())
    }

    pub fn guard_glob(&mut self, pattern: &str) -> Result<()> {
        let mut next = self.guard_globs.clone();
        next.insert(pattern.trim().to_owned());
        self.compiled_guard = Some(scope::compile_globs(&next.iter().collect::<Vec<_>>())?);
        self.guard_globs = next;
        Ok(())
    }

    pub fn clear_rules(&mut self) {
        self.allowed.clear();
        self.denied.clear();
        self.allow_globs.clear();
        self.deny_globs.clear();
        self.guard_globs.clear();
        self.compiled_allow = None;
        self.compiled_deny = None;
        self.compiled_guard = None;
    }

    #[must_use]
    pub fn snapshot(&self) -> Value {
        json!({
            "mode": self.mode.as_str(),
            "allowedCount": self.allowed.len(),
            "deniedCount": self.denied.len(),
            "allowedScopes": self.allowed,
            "deniedScopes": self.denied,
            "allowGlobs": self.allow_globs,
            "denyGlobs": self.deny_globs,
            "guardGlobs": self.guard_globs,
        })
    }

    pub(in crate::agent) fn receipt(&self) -> Message {
        let state = PersistedPolicy {
            mode: self.mode,
            allow_globs: self.allow_globs.clone(),
            deny_globs: self.deny_globs.clone(),
            guard_globs: self.guard_globs.clone(),
        };
        Message::ToolExchange {
            rows: vec![],
            display: vec![json!({
                "sessionUpdate": RECEIPT_UPDATE,
                "_meta": { (RECEIPT_UPDATE): state }
            })]
            .into(),
        }
    }

    pub(in crate::agent) fn restore(history: &[Message]) -> Self {
        let mut out = Self::default();
        let Some(saved) = history
            .iter()
            .rev()
            .filter_map(|m| match m {
                Message::ToolExchange { display, .. } => Some(display),
                _ => None,
            })
            .flat_map(|d| d.iter().rev())
            .find(|ev| ev["sessionUpdate"] == RECEIPT_UPDATE)
            .and_then(|ev| {
                serde_json::from_value::<PersistedPolicy>(ev["_meta"][RECEIPT_UPDATE].clone()).ok()
            })
        else {
            return out;
        };
        out.mode = saved.mode;
        for g in saved.allow_globs {
            let _ = out.allow_glob(&g);
        }
        for g in saved.deny_globs {
            let _ = out.deny_glob(&g);
        }
        for g in saved.guard_globs {
            let _ = out.guard_glob(&g);
        }
        out
    }

    fn is_guarded(&self, path: &str, static_sensitive: bool) -> bool {
        static_sensitive
            || self
                .compiled_guard
                .as_ref()
                .is_some_and(|set| set.is_match(path.trim_matches('/')))
    }

    pub(in crate::agent) fn evaluate(&self, scope: &PermissionScope) -> PolicyVerdict {
        let Some(key) = scope.rule_key() else {
            return PolicyVerdict::Allow;
        };
        if self.denied.contains(&key) {
            return PolicyVerdict::Deny(
                "The user denied this tool call (blocked for session)".to_owned(),
            );
        }
        if let PermissionScope::WorkspaceEdit { path, .. } = scope
            && self
                .compiled_deny
                .as_ref()
                .is_some_and(|set| set.is_match(path.trim_matches('/')))
        {
            return PolicyVerdict::Deny(
                "The user denied this tool call (matched session deny glob)".to_owned(),
            );
        }
        if self.mode == PermissionMode::ReadOnly && scope.blocked_in_read_only() {
            return PolicyVerdict::Deny(
                "Blocked by read-only permission mode: The user denied this tool call".to_owned(),
            );
        }
        if let PermissionScope::WorkspaceEdit {
            path, sensitive, ..
        } = scope
            && self.is_guarded(path, *sensitive)
        {
            return PolicyVerdict::Prompt;
        }
        if self.allowed.contains(&key) {
            return PolicyVerdict::Allow;
        }
        if let PermissionScope::WorkspaceEdit { path, .. } = scope
            && self
                .compiled_allow
                .as_ref()
                .is_some_and(|set| set.is_match(path.trim_matches('/')))
        {
            return PolicyVerdict::Allow;
        }
        if self.mode == PermissionMode::AutoEdit
            && matches!(
                scope,
                PermissionScope::WorkspaceEdit { .. } | PermissionScope::WorkspaceUi { .. }
            )
        {
            return PolicyVerdict::Allow;
        }
        PolicyVerdict::Prompt
    }

    pub(in crate::agent) fn apply_choice(
        &mut self,
        scope: &PermissionScope,
        decision: &Value,
    ) -> Result<()> {
        let outcome = &decision["outcome"];
        if outcome["outcome"] != "selected" {
            bail!("The user denied this tool call");
        }
        let option = outcome["optionId"]
            .as_str()
            .context("Missing permission optionId")?;
        let guarded = matches!(
            scope,
            PermissionScope::WorkspaceEdit {
                path,
                sensitive,
                ..
            } if self.is_guarded(path, *sensitive)
        );
        match option {
            "allow" => Ok(()),
            "allow_session" => {
                ensure!(
                    scope.allows_session_grant() && !guarded,
                    "Session-wide approval is not permitted for this sensitive operation"
                );
                if let Some(key) = scope.rule_key() {
                    self.denied.remove(&key);
                    self.allowed.insert(key);
                }
                Ok(())
            }
            "deny_session" => {
                if let Some(key) = scope.rule_key() {
                    self.allowed.remove(&key);
                    self.denied.insert(key);
                }
                bail!("The user denied this tool call (blocked for session)");
            }
            _ => bail!("The user denied this tool call"),
        }
    }
}

pub(in crate::agent) fn authorize_call(
    permissions: &Mutex<SessionPermissions>,
    host_request: &mut HostRequest,
    call_id: &str,
    title: &str,
    scope: &PermissionScope,
    state: &Mutex<State>,
) -> Result<()> {
    let (verdict, guarded) = {
        let perms = permissions.lock().expect("session permissions mutex");
        let g = matches!(
            scope,
            PermissionScope::WorkspaceEdit {
                path,
                sensitive,
                ..
            } if perms.is_guarded(path, *sensitive)
        );
        (perms.evaluate(scope), g)
    };
    match verdict {
        PolicyVerdict::Allow => Ok(()),
        PolicyVerdict::Deny(reason) => bail!("{reason}"),
        PolicyVerdict::Prompt => {
            let mut options = scope.prompt_options();
            if guarded {
                options.retain(|o| o["optionId"] != "allow_session");
            }
            let decision = host_request(
                "session/request_permission",
                json!({
                    "toolCall": {
                        "toolCallId": call_id,
                        "title": title,
                        "status": "pending"
                    },
                    "options": options
                }),
                state,
            )?;
            ensure_active(state)?;
            super::binding::authorize(state)?;
            permissions
                .lock()
                .expect("session permissions mutex")
                .apply_choice(scope, &decision)
        }
    }
}

#[cfg(test)]
mod tests;
