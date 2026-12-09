//! Outbound `session/request_permission` replies (structured option or custom `ask` text)
//! and `_tinyeditor/session/permissions` policy management on [`super::AcpClient`].

use anyhow::{Result, bail, ensure};
use serde_json::{Value, json};

use super::AcpClient;
use super::worker::PendingKind;

impl AcpClient {
    /// Answers a pending `session/request_permission` (`Some(option_id)` or `None` when cancelled).
    pub fn answer_permission(&self, request_id: u64, option_id: Option<&str>) -> Result<()> {
        let outcome = match option_id {
            Some(chosen) => json!({ "outcome": "selected", "optionId": chosen }),
            None => json!({ "outcome": "cancelled" }),
        };
        self.send_permission_outcome(request_id, &outcome)
    }

    /// Answers a pending `ask` question with free-form custom text typed by the user.
    pub fn answer_permission_custom(&self, request_id: u64, custom_text: &str) -> Result<()> {
        let trimmed = custom_text.trim();
        ensure!(!trimmed.is_empty(), "Provide a non-empty answer");
        let outcome = json!({
            "outcome": "selected",
            "optionId": crate::window::CUSTOM_OPTION_ID,
            "customText": trimmed,
        });
        self.send_permission_outcome(request_id, &outcome)
    }

    fn send_permission_outcome(&self, request_id: u64, outcome: &Value) -> Result<()> {
        let Ok(mut guard) = self.shared.lock() else {
            bail!("ACP state poisoned");
        };
        let Some(rpc_id) = guard.permissions.remove(&request_id) else {
            return Ok(());
        };
        let reply = crate::rpc::response(rpc_id, json!({ "outcome": outcome }));
        if !guard.send_raw(&reply) {
            bail!("ACP agent connection is closed");
        }
        Ok(())
    }

    /// Queries or updates the loaded session's permission rules (`_tinyeditor/session/permissions`).
    pub fn manage_permissions(&self, session: &str, mut params: Value) -> Result<()> {
        params["sessionId"] = json!(session);
        let ok = self.shared.lock().ok().is_some_and(|mut g| {
            g.send_request(
                crate::rpc::PERMISSIONS_METHOD,
                &params,
                PendingKind::Permissions {
                    session_id: session.to_owned(),
                },
            )
        });
        ensure!(ok, "ACP agent connection is closed");
        Ok(())
    }
}
