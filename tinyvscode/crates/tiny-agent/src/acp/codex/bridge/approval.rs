use std::collections::{BTreeSet, HashMap};

use super::{Bridge, Output, To};
use serde_json::{Value, json};

pub(super) struct Approval {
    pub(super) id: Value,
    pub(super) thread: String,
    turn: String,
    scope_key: String,
}

#[derive(Default)]
pub(super) struct ApprovalBook {
    pending: HashMap<u64, Approval>,
    allowed: BTreeSet<String>,
    denied: BTreeSet<String>,
}

impl ApprovalBook {
    pub(super) fn retain(&mut self, f: impl FnMut(&u64, &mut Approval) -> bool) {
        self.pending.retain(f);
    }
}

impl Bridge {
    pub(super) fn approval_response(&mut self, m: &Value) -> Output {
        let Some(approval) = m["id"]
            .as_u64()
            .and_then(|id| self.approvals.pending.remove(&id))
        else {
            return Vec::new();
        };
        let active = self
            .turns
            .get(&approval.thread)
            .is_some_and(|t| !t.cancel && t.remote.as_ref() == Some(&approval.turn));
        let selected = m.pointer("/result/outcome/outcome") == Some(&json!("selected"));
        let opt = m
            .pointer("/result/outcome/optionId")
            .and_then(Value::as_str);
        let decision = match (active && selected, opt) {
            (true, Some("allow")) => "accept",
            (true, Some("allow_session")) => {
                self.approvals.denied.remove(&approval.scope_key);
                self.approvals.allowed.insert(approval.scope_key);
                "accept"
            }
            (_, Some("deny_session")) => {
                self.approvals.allowed.remove(&approval.scope_key);
                self.approvals.denied.insert(approval.scope_key);
                "decline"
            }
            _ => "decline",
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
        let cwd = p["cwd"].as_str().unwrap_or_default();
        let scope_key = format!("{thread}:{method}:{cwd}:{detail}");
        if self.approvals.denied.contains(&scope_key) {
            return vec![(To::Server, json!({"id":id,"result":{"decision":"decline"}}))];
        }
        if self.approvals.allowed.contains(&scope_key) {
            return vec![(To::Server, json!({"id":id,"result":{"decision":"accept"}}))];
        }
        let title = format!(
            "Codex requests {method}\n{detail}\nWorking directory: {cwd}\n{}",
            p["reason"].as_str().unwrap_or_default()
        )
        .replace(self.secret.as_str(), "[redacted]");
        let key = self.next;
        self.next += 1;
        self.approvals.pending.insert(
            key,
            Approval {
                id: id.clone(),
                thread: thread.into(),
                turn: turn.into(),
                scope_key,
            },
        );
        vec![(
            To::Editor,
            json!({
                "jsonrpc": "2.0",
                "id": key,
                "method": "session/request_permission",
                "params": {
                    "sessionId": thread,
                    "toolCall": {"toolCallId": p["itemId"], "title": title},
                    "options": [
                        {"optionId": "allow", "name": "Allow once", "kind": "allow_once"},
                        {"optionId": "allow_session", "name": "Allow for session", "kind": "allow_always"},
                        {"optionId": "deny", "name": "Deny", "kind": "reject_once"},
                        {"optionId": "deny_session", "name": "Deny for session", "kind": "reject_always"}
                    ]
                }
            }),
        )]
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::codex::sessions::Sessions;

    #[test]
    fn codex_session_grants_and_blocks_apply_per_thread_and_command() {
        let root = std::env::current_dir().unwrap().canonicalize().unwrap();
        let dir = tempfile::tempdir().unwrap();
        let mut b = Bridge::new(
            root.clone(),
            "fixture",
            "secret".into(),
            Sessions::open(dir.path(), "secret", &[]).unwrap(),
        );
        b.editor(&json!({"id":1,"method":"initialize","params":{"protocolVersion":1}}))
            .unwrap();
        let new = b
            .editor(&json!({"id":2,"method":"session/new","params":{"cwd":root}}))
            .unwrap();
        b.server(&json!({"id":new[0].1["id"],"result":{"thread":{"id":"t1"}}}))
            .unwrap();
        let start = b
            .editor(&json!({"id":3,"method":"session/prompt","params":{"sessionId":"t1","prompt":[{"type":"text","text":"go"}]}}))
            .unwrap();
        b.server(&json!({"id":start[0].1["id"],"result":{"turn":{"id":"turn1"}}}))
            .unwrap();

        let req1 = b
            .server(&json!({"id":10,"method":"item/commandExecution/requestApproval","params":{"threadId":"t1","turnId":"turn1","itemId":"i1","cwd":"/ws","command":"cargo test"}}))
            .unwrap();
        assert!(req1[0].0 == To::Editor);
        let ack = b
            .editor(&json!({"id":req1[0].1["id"],"result":{"outcome":{"outcome":"selected","optionId":"allow_session"}}}))
            .unwrap();
        assert_eq!(ack[0].1, json!({"id":10,"result":{"decision":"accept"}}));

        // Same command in same thread auto-accepts immediately to Server!
        let req2 = b
            .server(&json!({"id":11,"method":"item/commandExecution/requestApproval","params":{"threadId":"t1","turnId":"turn1","itemId":"i2","cwd":"/ws","command":"cargo test"}}))
            .unwrap();
        assert_eq!(req2[0].1, json!({"id":11,"result":{"decision":"accept"}}));

        // Different command still prompts Editor, and `deny_session` blocks repeats!
        let req3 = b
            .server(&json!({"id":12,"method":"item/commandExecution/requestApproval","params":{"threadId":"t1","turnId":"turn1","itemId":"i3","cwd":"/ws","command":"rm -rf x"}}))
            .unwrap();
        assert_eq!(req3[0].1["method"], "session/request_permission");
        let deny = b
            .editor(&json!({"id":req3[0].1["id"],"result":{"outcome":{"outcome":"selected","optionId":"deny_session"}}}))
            .unwrap();
        assert_eq!(deny[0].1, json!({"id":12,"result":{"decision":"decline"}}));
        let req4 = b
            .server(&json!({"id":13,"method":"item/commandExecution/requestApproval","params":{"threadId":"t1","turnId":"turn1","itemId":"i4","cwd":"/ws","command":"rm -rf x"}}))
            .unwrap();
        assert_eq!(req4[0].1, json!({"id":13,"result":{"decision":"decline"}}));
    }
}
