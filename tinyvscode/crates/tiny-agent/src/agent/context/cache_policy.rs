//! Session prompt-cache retention policy (`short`, `hybrid`, `long`) across Anthropic, `OpenAI`, and Gemini.

use anyhow::{Result, bail};
use serde_json::{Value, json};
use std::sync::Arc;

use super::Message;

pub const CONFIG_ID: &str = "cache_policy";
const RECEIPT_UPDATE: &str = "_tinyeditor/cache_policy";

/// Prompt-cache lifetime strategy for a session.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum CachePolicy {
    /// Short rolling retention (`5m` Anthropic ephemeral, `OpenAI` `in_memory` sticky key, Gemini implicit).
    #[default]
    Short,
    /// Hybrid tiering (`1h` Anthropic stable `tools`+`system`+`workspace` prefix before `5m` rolling tail;
    /// `OpenAI` `in_memory` sticky key; Gemini implicit only: no `cachedContents` are created).
    Hybrid,
    /// Extended retention (`1h` Anthropic across all breakpoints; `OpenAI` `24h` `prompt_cache_retention`
    /// with automatic fallback on unsupported models; Gemini implicit only, as in `Short`).
    Long,
}

impl CachePolicy {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Short => "short",
            Self::Hybrid => "hybrid",
            Self::Long => "long",
        }
    }

    pub fn parse(raw: &str) -> Result<Self> {
        match raw.trim() {
            "short" => Ok(Self::Short),
            "hybrid" => Ok(Self::Hybrid),
            "long" => Ok(Self::Long),
            other => bail!("unsupported cache_policy `{other}`; expected short, hybrid, or long"),
        }
    }

    /// Whether stable prefix blocks (`tools`, `system`, `AGENTS.md`, skill index) use 1-hour TTL on Anthropic.
    #[must_use]
    pub const fn one_hour_prefix(self) -> bool {
        matches!(self, Self::Hybrid | Self::Long)
    }

    /// Whether the fast-moving rolling conversation breakpoint uses 1-hour TTL on Anthropic.
    #[must_use]
    pub const fn one_hour_rolling(self) -> bool {
        matches!(self, Self::Long)
    }

    /// Optional `OpenAI` `prompt_cache_retention` value (`"24h"` extended retention has zero write
    /// surcharge on `OpenAI`, so both `Hybrid` and `Long` enable `"24h"`, while `Short` uses the
    /// default automatic in-memory tier).
    #[must_use]
    pub const fn openai_retention(self) -> Option<&'static str> {
        match self {
            Self::Short => None,
            Self::Hybrid | Self::Long => Some("24h"),
        }
    }

    #[must_use]
    pub fn config_option(self) -> Value {
        json!({
            "id": CONFIG_ID,
            "category": "cache",
            "name": "Prompt cache",
            "type": "select",
            "currentValue": self.as_str(),
            "options": [
                {
                    "value": "short",
                    "name": "Short (5m / in-memory)",
                    "description": "Default fast rolling cache for active coding turns."
                },
                {
                    "value": "hybrid",
                    "name": "Hybrid (1h base + 5m chat)",
                    "description": "1h retention on tools, system, and workspace rules; 5m on rolling steps."
                },
                {
                    "value": "long",
                    "name": "Long (1h / 24h extended)",
                    "description": "Extended 1h Anthropic and 24h OpenAI retention across pauses."
                }
            ]
        })
    }

    #[must_use]
    pub(in crate::agent) fn receipt(self) -> Message {
        Message::ToolExchange {
            rows: Vec::new(),
            display: Arc::from([json!({
                "sessionUpdate": RECEIPT_UPDATE,
                "policy": self.as_str(),
            })]),
        }
    }

    #[must_use]
    pub(in crate::agent) fn restore(history: &[Message], default_one_hour: bool) -> Self {
        for message in history.iter().rev() {
            let Message::ToolExchange { display, .. } = message else {
                continue;
            };
            for ev in display.iter().rev() {
                if ev["sessionUpdate"] == RECEIPT_UPDATE
                    && let Some(raw) = ev["policy"].as_str()
                    && let Ok(parsed) = Self::parse(raw)
                {
                    return parsed;
                }
            }
        }
        if default_one_hour {
            Self::Long
        } else {
            Self::Short
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cache_policy_round_trips_and_orders_anthropic_ttls_monotonically() {
        for policy in [CachePolicy::Short, CachePolicy::Hybrid, CachePolicy::Long] {
            assert_eq!(CachePolicy::parse(policy.as_str()).unwrap(), policy);
            // Anthropic constraint: 1h entries must never appear after 5m entries.
            assert!(!policy.one_hour_rolling() || policy.one_hour_prefix());
        }
        assert!(CachePolicy::parse("forever").is_err());

        let history = vec![
            CachePolicy::Short.receipt(),
            Message::User("turn".into()),
            CachePolicy::Hybrid.receipt(),
        ];
        assert_eq!(CachePolicy::restore(&history, false), CachePolicy::Hybrid);
        assert_eq!(CachePolicy::restore(&[], true), CachePolicy::Long);
        assert_eq!(CachePolicy::restore(&[], false), CachePolicy::Short);
    }
}
