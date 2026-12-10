//! A profile's `reasoning` and `max_output_tokens`, written onto every request in the vendor's
//! own fields: Anthropic `output_config.effort` and `max_tokens`, `OpenAI` Chat
//! `reasoning_effort` and `max_completion_tokens`, `OpenAI` Responses `reasoning.effort` and
//! `max_output_tokens`, Gemini `generationConfig.thinkingConfig` and `maxOutputTokens`.
//! What the person left unset is not sent, so a compatible server sees the plain body.
use super::super::{Request, TurnRole, Wire};
use crate::agent::TurnOptions;
use serde_json::{Value, json};
use tiny_config::{AgentProfile, ReasoningLevel};

/// The reasoning settings every request of a profile's turns carries.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Reasoning {
    pub level: Option<ReasoningLevel>,
    pub max_output_tokens: Option<u32>,
}

impl Reasoning {
    #[must_use]
    pub fn of(profile: &AgentProfile) -> Self {
        Self {
            level: profile.reasoning,
            max_output_tokens: profile.max_output_tokens,
        }
    }
}

impl TurnOptions {
    /// Options for a turn of a profile with these reasoning settings.
    #[must_use]
    pub fn with_reasoning(reasoning: Reasoning) -> Self {
        Self {
            reasoning,
            ..Self::default()
        }
    }
}

/// Anthropic `max_tokens` when the person set no ceiling. Thinking counts toward it, so
/// adaptive thinking gets room: 64,000 on a streamed request, 16,384 on a buffered one (which
/// must finish inside one HTTP response). Without thinking the endpoint may be an
/// Anthropic-compatible server with a smaller output limit, so it keeps 8,192.
pub(in crate::agent) const fn anthropic_max_tokens(
    adaptive_thinking: bool,
    streaming: bool,
) -> u32 {
    match (adaptive_thinking, streaming) {
        (false, _) => 8_192,
        (true, false) => 16_384,
        (true, true) => 64_000,
    }
}

/// Writes the settings onto `body`. A pre-warm keeps its own tiny output cap but the same
/// reasoning fields, so it warms the cache the real request reads. `refused` drops the
/// reasoning fields after the provider rejected them once in this turn.
pub(in crate::agent) fn apply(request: &Request, body: &mut Value, streaming: bool, refused: bool) {
    let Reasoning {
        level,
        max_output_tokens,
    } = request.options.reasoning;
    let level = level.filter(|_| !refused);
    let cap = request.options.role != TurnRole::Prewarm;
    match request.wire {
        Wire::AnthropicMessages { adaptive_thinking } => {
            if let Some(level) = level {
                body["output_config"]["effort"] = json!(anthropic_effort(level));
            }
            if cap {
                let limit = max_output_tokens
                    .unwrap_or_else(|| anthropic_max_tokens(adaptive_thinking, streaming));
                body["max_tokens"] = json!(limit);
            }
        }
        Wire::OpenAiChat => {
            if let Some(level) = level {
                body["reasoning_effort"] = json!(openai_effort(level));
            }
            if let Some(limit) = max_output_tokens.filter(|_| cap) {
                body["max_completion_tokens"] = json!(limit);
            }
        }
        Wire::OpenAiResponses => {
            if !refused {
                // Summaries are what the chat shows as reasoning; the encrypted reasoning is
                // what each round sends back (`api/docs/guides/reasoning`).
                body["reasoning"]["summary"] = json!("auto");
                body["include"] = json!(["reasoning.encrypted_content"]);
            }
            if let Some(level) = level {
                body["reasoning"]["effort"] = json!(openai_effort(level));
            }
            if let Some(limit) = max_output_tokens.filter(|_| cap) {
                body["max_output_tokens"] = json!(limit);
            }
        }
        Wire::GeminiGenerateContent => {
            if !refused && let Some(thinking) = gemini_thinking(&request.model, level) {
                body["generationConfig"]["thinkingConfig"] = thinking;
            }
            if let Some(limit) = max_output_tokens.filter(|_| cap) {
                body["generationConfig"]["maxOutputTokens"] = json!(limit);
            }
        }
    }
}

/// Removes the reasoning fields after a provider refused one; `false` when none was sent. A
/// Responses summary goes alone first: an organization that is not verified for summaries
/// refuses `reasoning.summary` and nothing else.
pub(in crate::agent) fn strip(body: &mut Value) -> bool {
    let Some(map) = body.as_object_mut() else {
        return false;
    };
    if let Some(Value::Object(reasoning)) = map.get_mut("reasoning")
        && reasoning.remove("summary").is_some()
    {
        if reasoning.is_empty() {
            map.remove("reasoning");
        }
        return true;
    }
    let mut changed = map.remove("reasoning_effort").is_some();
    changed |= map.remove("reasoning").is_some();
    changed |= map.remove("include").is_some();
    for (outer, inner) in [
        ("output_config", "effort"),
        ("generationConfig", "thinkingConfig"),
    ] {
        if let Some(Value::Object(config)) = map.get_mut(outer) {
            changed |= config.remove(inner).is_some();
            if config.is_empty() {
                map.remove(outer);
            }
        }
    }
    changed
}

const fn anthropic_effort(level: ReasoningLevel) -> &'static str {
    match level {
        ReasoningLevel::Low => "low",
        ReasoningLevel::Medium => "medium",
        ReasoningLevel::High => "high",
        ReasoningLevel::Xhigh => "xhigh",
        ReasoningLevel::Max => "max",
    }
}

/// `OpenAI` has no level above `xhigh`.
const fn openai_effort(level: ReasoningLevel) -> &'static str {
    match level {
        ReasoningLevel::Low => "low",
        ReasoningLevel::Medium => "medium",
        ReasoningLevel::High => "high",
        ReasoningLevel::Xhigh | ReasoningLevel::Max => "xhigh",
    }
}

/// How a Gemini model takes its thinking setting, from its id.
#[derive(Debug, PartialEq, Eq)]
enum GeminiThinking {
    /// Gemini 3 and later, and the `-latest` aliases that follow them: `thinkingLevel`.
    Level,
    /// Gemini 2.5: `thinkingBudget` in tokens.
    Budget,
}

/// Gemini 3 and later (and the `-latest` aliases that follow them).
pub(super) fn gemini_three_or_later(model: &str) -> bool {
    gemini_family(model) == Some(GeminiThinking::Level)
}

fn gemini_family(model: &str) -> Option<GeminiThinking> {
    let id = model.rsplit('/').next().unwrap_or(model);
    let rest = id.strip_prefix("gemini-")?;
    let version = rest.split('-').next()?;
    let mut parts = version.split('.');
    let Some(Ok(major)) = parts.next().map(str::parse::<u32>) else {
        return rest.ends_with("-latest").then_some(GeminiThinking::Level);
    };
    match (major, parts.next()) {
        (3.., _) => Some(GeminiThinking::Level),
        (2, Some("5")) => Some(GeminiThinking::Budget),
        _ => None,
    }
}

/// `thinkingConfig` for a thinking model: thought summaries always, plus the level or budget
/// the person chose. Models without thinking (Gemini 2.0 and older, unknown ids) get none,
/// since they reject the field.
fn gemini_thinking(model: &str, level: Option<ReasoningLevel>) -> Option<Value> {
    let family = gemini_family(model)?;
    let mut config = json!({"includeThoughts": true});
    match (family, level) {
        (_, None) => {}
        (GeminiThinking::Level, Some(level)) => {
            config["thinkingLevel"] = json!(match level {
                ReasoningLevel::Low => "low",
                ReasoningLevel::Medium => "medium",
                ReasoningLevel::High | ReasoningLevel::Xhigh | ReasoningLevel::Max => "high",
            });
        }
        (GeminiThinking::Budget, Some(level)) => {
            // Gemini 2.5 Flash accepts up to 24,576 thinking tokens and Pro up to 32,768.
            config["thinkingBudget"] = json!(match level {
                ReasoningLevel::Low => 1_024,
                ReasoningLevel::Medium => 8_192,
                ReasoningLevel::High | ReasoningLevel::Xhigh | ReasoningLevel::Max => 24_576,
            });
        }
    }
    Some(config)
}

#[cfg(test)]
#[path = "reasoning_tests.rs"]
mod tests;
