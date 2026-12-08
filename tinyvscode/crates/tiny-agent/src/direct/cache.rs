//! Count only cache tokens reported by the provider. No prompt or tool result is retained here.
use super::{Value, Wire, json};

#[derive(Default)]
pub(super) struct Usage {
    responses: u64,
    read: Option<u64>,
    writes: Option<u64>,
    read_reports: u64,
    write_reports: u64,
}

impl Usage {
    pub fn observe(&mut self, wire: Wire, response: &Value) {
        let (read, writes) = match wire {
            Wire::OpenAiChat => (
                response.pointer("/usage/prompt_tokens_details/cached_tokens"),
                None,
            ),
            Wire::AnthropicMessages { .. } => (
                response.pointer("/usage/cache_read_input_tokens"),
                response.pointer("/usage/cache_creation_input_tokens"),
            ),
            Wire::GeminiGenerateContent => (
                response.pointer("/usageMetadata/cachedContentTokenCount"),
                None,
            ),
        };
        self.responses += 1;
        if let Some(n) = read.and_then(Value::as_u64) {
            self.read = Some(self.read.unwrap_or_default().saturating_add(n));
            self.read_reports += 1;
        }
        if let Some(n) = writes.and_then(Value::as_u64) {
            self.writes = Some(self.writes.unwrap_or_default().saturating_add(n));
            self.write_reports += 1;
        }
    }

    pub fn attach(&self, result: &mut Value) {
        if self.read.is_none() && self.writes.is_none() {
            return;
        }
        result["_meta"]["tinyeditor/cacheUsage"] = json!({
            "responses": self.responses, "reportedReadTokens":self.read, "readReports":self.read_reports,
            "reportedWriteTokens":self.writes, "writeReports":self.write_reports
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn cache_reports_distinguish_zero_missing_and_partial_across_wires() {
        let mut count = Usage::default();
        count.observe(Wire::OpenAiChat, &json!({}));
        let mut result = json!({});
        count.attach(&mut result);
        assert!(result.get("_meta").is_none());
        count.observe(
            Wire::OpenAiChat,
            &json!({"usage":{"prompt_tokens_details":{"cached_tokens":0}}}),
        );
        count.observe(
            Wire::AnthropicMessages {
                adaptive_thinking: false,
            },
            &json!({"usage":{"cache_read_input_tokens":14,"cache_creation_input_tokens":9}}),
        );
        count.observe(
            Wire::GeminiGenerateContent,
            &json!({"usageMetadata":{"cachedContentTokenCount":7}}),
        );
        count.attach(&mut result);
        assert_eq!(
            result["_meta"]["tinyeditor/cacheUsage"],
            json!({"responses":4,"reportedReadTokens":21,"readReports":3,"reportedWriteTokens":9,"writeReports":1})
        );
    }
}
