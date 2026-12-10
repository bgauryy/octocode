//! Normalize native response counters before folding tool rounds and advisory calls into their shared turn.
use super::{Value, Wire};
use crate::usage::{ProviderRateLimit, TurnUsage as Usage};

impl Usage {
    pub(in crate::agent) fn observe(&mut self, wire: Wire, response: &Value) {
        let mut reasoning = None;
        let mut long_ttl_write = None;
        let mut short_ttl_write = None;
        let (input, output, read, write) = match wire {
            Wire::OpenAiChat => {
                let u = &response["usage"];
                reasoning = u["completion_tokens_details"]["reasoning_tokens"].as_u64();
                (
                    exact(&u["prompt_tokens"]),
                    exact(&u["completion_tokens"]),
                    u["prompt_tokens_details"]["cached_tokens"].as_u64(),
                    u["prompt_tokens_details"]["cache_write_tokens"].as_u64(),
                )
            }
            Wire::OpenAiResponses => {
                let u = &response["usage"];
                reasoning = u["output_tokens_details"]["reasoning_tokens"].as_u64();
                (
                    exact(&u["input_tokens"]),
                    exact(&u["output_tokens"]),
                    u["input_tokens_details"]["cached_tokens"].as_u64(),
                    u["input_tokens_details"]["cache_write_tokens"].as_u64(),
                )
            }
            Wire::AnthropicMessages { .. } => {
                let u = &response["usage"];
                let read = u["cache_read_input_tokens"].as_u64();
                let write = u["cache_creation_input_tokens"].as_u64();
                long_ttl_write = u["cache_creation"]["ephemeral_1h_input_tokens"].as_u64();
                short_ttl_write = u["cache_creation"]["ephemeral_5m_input_tokens"].as_u64();
                let input = parts(&[u["input_tokens"].as_u64(), read, write]);
                (input, exact(&u["output_tokens"]), read, write)
            }
            Wire::GeminiGenerateContent => {
                let u = &response["usageMetadata"];
                let mut components = [
                    u["promptTokenCount"].as_u64(),
                    u["toolUsePromptTokenCount"].as_u64(),
                    u["candidatesTokenCount"].as_u64(),
                    u["thoughtsTokenCount"].as_u64(),
                ];
                let missing = components.iter().filter(|v| v.is_none()).count();
                if let Some(remainder) = u["totalTokenCount"].as_u64().and_then(|total| {
                    total.checked_sub(
                        components
                            .iter()
                            .flatten()
                            .copied()
                            .try_fold(0u64, u64::checked_add)?,
                    )
                }) && (missing == 1 || remainder == 0)
                {
                    for c in &mut components {
                        if c.is_none() {
                            *c = Some(remainder);
                        }
                    }
                }
                reasoning = components[3];
                (
                    parts(&components[..2]),
                    parts(&components[2..]),
                    u["cachedContentTokenCount"].as_u64(),
                    None,
                )
            }
        };
        self.responses = Some(self.responses.unwrap_or(0) + 1);
        if input.1 && input.0.is_some() {
            self.last_prompt = input.0;
        }
        self.input.add(input.0, input.1);
        self.output.add(output.0, output.1);
        self.cache_read.add(read, true);
        self.cache_write.add(write, true);
        self.reasoning.add(reasoning, true);
        self.cache_write_1h.add(long_ttl_write, true);
        self.cache_write_5m.add(short_ttl_write, true);
    }

    pub(in crate::agent) fn observe_transport(
        &mut self,
        latency_ms: u64,
        rate_limit: ProviderRateLimit,
    ) {
        self.latency_ms = Some(self.latency_ms.unwrap_or(0).saturating_add(latency_ms));
        if !rate_limit.is_empty() {
            self.rate_limit = Some(rate_limit);
        }
    }
}

fn exact(value: &Value) -> (Option<u64>, bool) {
    (value.as_u64(), true)
}

fn parts(values: &[Option<u64>]) -> (Option<u64>, bool) {
    let mut seen = values.iter().flatten().copied();
    let Some(first) = seen.next() else {
        return (None, false);
    };
    let sum = seen.try_fold(first, u64::checked_add);
    (
        Some(sum.unwrap_or(u64::MAX)),
        sum.is_some() && values.iter().all(Option::is_some),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn counts_input_once_and_labels_missing_response_or_component() {
        let mut usage = Usage::default();
        usage.observe(
            Wire::OpenAiChat,
            &json!({"usage":{"prompt_tokens":80,"completion_tokens":10,"prompt_tokens_details":{"cached_tokens":20,"cache_write_tokens":0},"completion_tokens_details":{"reasoning_tokens":4}}}),
        );
        usage.observe(
            Wire::AnthropicMessages {
                adaptive_thinking: true,
            },
            &json!({"usage":{"input_tokens":7,"cache_read_input_tokens":20,"cache_creation_input_tokens":3,"cache_creation":{"ephemeral_1h_input_tokens":3,"ephemeral_5m_input_tokens":0},"output_tokens":5}}),
        );
        usage.observe(
            Wire::GeminiGenerateContent,
            &json!({"usageMetadata":{"promptTokenCount":30,"candidatesTokenCount":2,"thoughtsTokenCount":8,"totalTokenCount":40}}),
        );
        usage.observe(Wire::OpenAiChat, &json!({}));
        assert_eq!(usage.input.tokens, Some(140));
        // The gauge is the last reported prompt, never the turn's sum: Gemini's 30.
        assert_eq!(usage.last_prompt, Some(30));
        assert_eq!(usage.gauge(), Some((30, None)));
        assert_eq!(usage.output.tokens, Some(25));
        assert_eq!(usage.cache_read.tokens, Some(40));
        assert_eq!(usage.cache_write.tokens, Some(3));
        assert_eq!(usage.reasoning.tokens, Some(12));
        assert_eq!(usage.cache_write_1h.tokens, Some(3));
        assert_eq!(usage.cache_write_5m.tokens, Some(0));
        assert_eq!(usage.responses, Some(4));
        assert_eq!(usage.input.complete_reports, 3);
        assert_eq!(usage.cache_write.complete_reports, 2);
        assert!(usage.label().contains("≥140 in"));
        assert!(usage.label().contains("12 reasoning"));
        let mut output = json!({});
        usage.attach(&mut output);
        assert_eq!(Usage::from_metadata(&output), Some(usage));
    }

    #[test]
    fn incomplete_native_component_is_a_lower_bound_and_zero_is_observed() {
        let mut usage = Usage::default();
        usage.observe(
            Wire::AnthropicMessages {
                adaptive_thinking: false,
            },
            &json!({"usage":{"input_tokens":3,"output_tokens":0}}),
        );
        assert_eq!(usage.input.complete_reports, 0);
        assert!(usage.last_prompt.is_none());
        assert_eq!(usage.input.tokens, Some(3));
        assert!(usage.label().contains("≥3 in · 0 out · — cache read"));
    }
}
