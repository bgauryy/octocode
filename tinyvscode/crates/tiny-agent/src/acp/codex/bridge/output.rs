//! Project command output deltas as ACP snapshots, scoped to one turn and tool ID.
use super::{Value, display, json};
use std::collections::HashMap;

#[derive(Default)]
pub(super) struct ToolStreams(HashMap<String, String>);

impl ToolStreams {
    pub(super) fn project(&mut self, method: &str, params: &Value, secret: &str) -> Option<Value> {
        if method == "item/commandExecution/outputDelta" {
            let id = params["itemId"].as_str()?;
            let delta = params["delta"].as_str()?;
            let text = self.0.entry(id.to_owned()).or_default();
            text.push_str(delta);
            // Hold a possible credential prefix until the next chunk disambiguates it.
            let hold = secret
                .char_indices()
                .skip(1)
                .map(|(at, _)| at)
                .filter(|&at| text.ends_with(&secret[..at]))
                .max()
                .unwrap_or(0);
            let visible = redact(&text[..text.len() - hold], secret);
            return Some(json!({"sessionUpdate":"tool_call_update", "toolCallId":id,
                "content":[{"type":"content", "content":{"type":"text", "text":visible}}]}));
        }
        let mut update = display::live(method, params, secret);
        if method == "item/completed"
            && let Some(id) = params["item"]["id"].as_str()
            && let Some(text) = self.0.remove(id)
            && params["item"]["aggregatedOutput"].as_str().is_none()
            && let Some(update) = &mut update
        {
            update["content"] = json!([{"type":"content", "content":{"type":"text", "text":redact(&text, secret)}}]);
        }
        update
    }
}

fn redact(text: &str, secret: &str) -> String {
    if secret.is_empty() {
        text.to_owned()
    } else {
        text.replace(secret, "[redacted]")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn interleaved_commands_stream_independently_and_redact_split_credentials() {
        let mut streams = ToolStreams::default();
        let delta = |id, text| json!({"itemId":id,"delta":text});
        let first = streams
            .project(
                "item/commandExecution/outputDelta",
                &delta("a", "hello KE"),
                "KEY",
            )
            .unwrap();
        assert_eq!(first["content"][0]["content"]["text"], "hello ");
        let other = streams
            .project(
                "item/commandExecution/outputDelta",
                &delta("b", "other"),
                "KEY",
            )
            .unwrap();
        assert_eq!(other["content"][0]["content"]["text"], "other");
        let next = streams
            .project(
                "item/commandExecution/outputDelta",
                &delta("a", "Y 🦀"),
                "KEY",
            )
            .unwrap();
        assert_eq!(next["content"][0]["content"]["text"], "hello [redacted] 🦀");
        assert!(
            next.get("status").is_none(),
            "output alone does not imply completion"
        );
        let final_item = json!({"item":{"id":"a","type":"commandExecution","status":"completed"}});
        let end = streams
            .project("item/completed", &final_item, "KEY")
            .unwrap();
        assert_eq!(end["status"], "completed");
        assert_eq!(end["content"], next["content"]);
        assert!(!streams.0.contains_key("a"));
        assert!(streams.0.contains_key("b"));
    }
}
