use super::{Approval, Bridge, Output, To};
use serde_json::{Value, json};
impl Bridge {
    pub(super) fn approval_response(&mut self, m: &Value) -> Output {
        let Some(approval) = m["id"].as_u64().and_then(|id| self.approvals.remove(&id)) else {
            return Vec::new();
        };
        let active = self
            .turns
            .get(&approval.thread)
            .is_some_and(|t| !t.cancel && t.remote.as_ref() == Some(&approval.turn));
        let selected = m.pointer("/result/outcome/outcome") == Some(&json!("selected"))
            && m.pointer("/result/outcome/optionId") == Some(&json!("allow"));
        let decision = if active && selected {
            "accept"
        } else {
            "decline"
        };
        vec![(
            To::Server,
            json!({"id":approval.id,"result":{"decision":decision}}),
        )]
    }

    pub(super) fn approval(&mut self, method: &str, thread: &str, p: &Value, id: &Value) -> Output {
        if method != "item/commandExecution/requestApproval"
            && method != "item/fileChange/requestApproval"
        {
            return vec![(
                To::Server,
                json!({"id":id,"error":{"code":-32601,"message":"Unsupported Codex request"}}),
            )];
        }
        let turn = p["turnId"].as_str().unwrap_or_default();
        let active = self
            .turns
            .get(thread)
            .is_some_and(|t| !t.cancel && t.remote.as_deref() == Some(turn));
        let detail = if method == "item/commandExecution/requestApproval" {
            p["command"].as_str()
        } else {
            p["grantRoot"].as_str()
        };
        let Some(detail) = detail.filter(|s| !s.is_empty() && active) else {
            return vec![(To::Server, json!({"id":id,"result":{"decision":"decline"}}))];
        };
        let title = format!(
            "Codex requests {method}\n{detail}\nWorking directory: {}\n{}",
            p["cwd"].as_str().unwrap_or_default(),
            p["reason"].as_str().unwrap_or_default()
        )
        .replace(&self.secret, "[redacted]");
        let key = self.next;
        self.next += 1;
        self.approvals.insert(
            key,
            Approval {
                id: id.clone(),
                thread: thread.into(),
                turn: turn.into(),
            },
        );
        vec![(
            To::Editor,
            json!({"jsonrpc":"2.0","id":key,"method":"session/request_permission","params":{"sessionId":thread,"toolCall":{"toolCallId":p["itemId"],"title":title},"options":[{"optionId":"allow","name":"Allow once","kind":"allow_once"},{"optionId":"deny","name":"Deny","kind":"reject_once"}]}}),
        )]
    }
}
