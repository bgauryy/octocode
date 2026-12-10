//! Validate the negotiated wire before sending sessions or optional prompt content.
use anyhow::{Result, ensure};
use serde_json::Value;

use super::{AcpEvent, Shared, types::parse_capabilities};

#[derive(Default)]
pub(super) struct PromptCapabilities {
    supported: std::collections::BTreeSet<&'static str>,
}

impl PromptCapabilities {
    pub(super) fn validate(&self, blocks: &[Value]) -> Result<()> {
        for block in blocks {
            let kind = block["type"].as_str().unwrap_or("missing type");
            let allowed = matches!(kind, "text" | "resource_link") || self.supported.contains(kind);
            ensure!(
                allowed,
                "ACP agent does not support `{kind}` prompt content; remove that attachment or choose an agent that advertises it"
            );
        }
        Ok(())
    }
}

pub(super) fn initialize(shared: &mut Shared, result: &Value) -> AcpEvent {
    if result["protocolVersion"].as_u64() != Some(1) {
        shared.stdin.take();
        shared.pending.clear();
        return AcpEvent::Error(format!(
            "Unsupported ACP protocol version {}; tinyeditor supports version 1",
            result["protocolVersion"]
        ));
    }
    let caps = &result["agentCapabilities"]["promptCapabilities"];
    shared.prompt_capabilities = PromptCapabilities {
        supported: [
            ("image", caps["image"] == true),
            ("audio", caps["audio"] == true),
            ("resource", caps["embeddedContext"] == true),
            ("document", caps["_meta"]["tinyeditor/document"] == true),
        ]
        .into_iter()
        .filter_map(|(kind, enabled)| enabled.then_some(kind))
        .collect(),
    };
    AcpEvent::Initialized(parse_capabilities(result))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn initialization_rejects_missing_or_unsupported_versions_and_retains_capabilities() {
        let mut shared = Shared {
            stdin: None,
            next_id: 1,
            pending: std::collections::HashMap::new(),
            permissions: std::collections::HashMap::new(),
            next_perm: 0,
            listing: None,
            stderr_tail: std::collections::VecDeque::new(),
            prompt_capabilities: PromptCapabilities::default(),
        };
        for version in [Value::Null, json!(2), json!("1")] {
            assert!(matches!(
                initialize(&mut shared, &json!({"protocolVersion":version})),
                AcpEvent::Error(_)
            ));
        }
        assert!(matches!(
            initialize(
                &mut shared,
                &json!({"protocolVersion":1,"agentCapabilities":{"promptCapabilities":{"image":true}}})
            ),
            AcpEvent::Initialized(_)
        ));
        assert!(
            shared
                .prompt_capabilities
                .validate(&[json!({"type":"image"})])
                .is_ok()
        );
        assert!(
            shared
                .prompt_capabilities
                .validate(&[json!({"type":"document"})])
                .is_err()
        );
    }

    #[test]
    fn optional_content_is_denied_by_default_and_enabled_independently() {
        let mut caps = PromptCapabilities::default();
        for kind in ["text", "resource_link"] {
            assert!(caps.validate(&[json!({"type":kind})]).is_ok());
        }
        for kind in ["image", "audio", "resource", "document", "unknown"] {
            assert!(caps.validate(&[json!({"type":kind})]).is_err());
        }
        caps.supported.insert("image");
        assert!(caps.validate(&[json!({"type":"image"})]).is_ok());
        assert!(caps.validate(&[json!({"type":"document"})]).is_err());
    }
}
