//! ACP `usage_update` reports a context gauge. Keep the latest snapshot for the matching turn.
use super::{AcpEvent, PendingKind, Shared};
use crate::usage::ContextWindow;
use serde_json::Value;
use std::sync::{Arc, Mutex};

pub(super) fn record_context(p: &Value, shared: &Arc<Mutex<Shared>>) -> bool {
    let update = &p["update"];
    if update["sessionUpdate"] != "usage_update" {
        return false;
    }
    if let (Some(id), Some(used), Some(size), Ok(mut state)) = (
        p["sessionId"].as_str(),
        update["used"].as_u64(),
        update["size"].as_u64(),
        shared.lock(),
    ) {
        for pending in state.pending.values_mut() {
            if let PendingKind::Prompt {
                session_id,
                context,
            } = pending
                && session_id == id
            {
                *context = Some(ContextWindow { used, size });
            }
        }
    }
    true
}

pub(super) fn finished(
    session_id: String,
    result: &Value,
    context: Option<ContextWindow>,
) -> AcpEvent {
    let stop_reason = result
        .get("stopReason")
        .and_then(Value::as_str)
        .unwrap_or("end_turn")
        .to_owned();
    let mut usage = crate::usage::TurnUsage::from_metadata(result);
    if let Some(context) = context {
        usage
            .get_or_insert_with(crate::usage::TurnUsage::default)
            .context = Some(context);
    }
    AcpEvent::TurnFinished {
        usage: usage.map(Box::new),
        session_id,
        stop_reason,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    #[test]
    fn external_context_gauge_is_distinct_from_token_usage_and_replaces_old_snapshots() {
        let shared = Arc::new(Mutex::new(Shared {
            stdin: None,
            next_id: 1,
            prompt_capabilities: super::super::negotiation::PromptCapabilities::default(),
            pending: [
                (
                    1,
                    PendingKind::Prompt {
                        session_id: "a".into(),
                        context: None,
                    },
                ),
                (
                    2,
                    PendingKind::Prompt {
                        session_id: "b".into(),
                        context: None,
                    },
                ),
            ]
            .into(),
            permissions: std::collections::HashMap::new(),
            next_perm: 0,
            listing: None,
            stderr_tail: std::collections::VecDeque::new(),
        }));
        for used in [10, 9] {
            record_context(
                &json!({"sessionId":"b","update":{"sessionUpdate":"usage_update","used":used,"size":100}}),
                &shared,
            );
        }
        let guard = shared.lock().unwrap();
        assert!(matches!(
            guard.pending.get(&1),
            Some(PendingKind::Prompt { context: None, .. })
        ));
        let Some(PendingKind::Prompt { context, .. }) = guard.pending.get(&2) else {
            panic!()
        };
        let AcpEvent::TurnFinished {
            usage: Some(report),
            ..
        } = finished("b".into(), &json!({}), *context)
        else {
            panic!()
        };
        assert_eq!(report.label(), "Context · 9 of 100 tokens");
        assert_eq!(report.input.tokens, None);
        assert_eq!(report.responses, None);
    }
}
