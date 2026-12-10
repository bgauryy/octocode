//! Provider-reported per-turn token counts, cache-tier breakdowns, latency, and rate-limit telemetry.
//! Missing counters and observed zeroes are distinct.
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

pub const META: &str = "tinyeditor/tokenUsage";
pub const HISTORY_UPDATE: &str = "_tinyeditor/token_usage";

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Count {
    pub tokens: Option<u64>,
    pub reports: u64,
    pub complete_reports: u64,
}

impl Count {
    #[must_use]
    pub const fn is_empty(&self) -> bool {
        self.tokens.is_none() && self.reports == 0 && self.complete_reports == 0
    }

    pub(crate) fn add(&mut self, value: Option<u64>, complete: bool) {
        if let Some(value) = value {
            let sum = self.tokens.unwrap_or(0).checked_add(value);
            self.tokens = Some(sum.unwrap_or(u64::MAX));
            self.reports += 1;
            self.complete_reports += u64::from(complete && sum.is_some());
        }
    }

    pub(crate) fn merge(&mut self, other: Self) {
        if let Some(tokens) = other.tokens {
            self.tokens = Some(self.tokens.unwrap_or(0).saturating_add(tokens));
            self.reports = self.reports.saturating_add(other.reports);
            self.complete_reports = self.complete_reports.saturating_add(other.complete_reports);
        }
    }

    fn display(self, expected: u64) -> String {
        self.tokens.map_or_else(
            || "—".into(),
            |tokens| {
                if self.complete_reports == expected {
                    tokens.to_string()
                } else {
                    format!("≥{tokens}")
                }
            },
        )
    }
}

/// Provider HTTP response telemetry (remaining quota & request trace ID) captured with zero token cost.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct ProviderRateLimit {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub requests_remaining: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tokens_remaining: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub request_id: Option<String>,
}

impl ProviderRateLimit {
    #[must_use]
    pub const fn is_empty(&self) -> bool {
        self.requests_remaining.is_none()
            && self.tokens_remaining.is_none()
            && self.request_id.is_none()
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct TurnUsage {
    /// The window gauge: the last request's prompt against the window a source states.
    pub context: Option<ContextWindow>,
    /// The last main-context request's whole prompt (cached and cache-written part included):
    /// what occupies the window now, known even when no source states the window. Workers'
    /// requests never set it, so [`Self::merge`] leaves it alone.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_prompt: Option<u64>,
    /// None when a vendor reports one turn aggregate without the number of underlying responses.
    pub responses: Option<u64>,
    pub input: Count,
    pub output: Count,
    pub cache_read: Count,
    pub cache_write: Count,
    #[serde(default, skip_serializing_if = "Count::is_empty")]
    pub reasoning: Count,
    #[serde(default, skip_serializing_if = "Count::is_empty")]
    pub cache_write_1h: Count,
    #[serde(default, skip_serializing_if = "Count::is_empty")]
    pub cache_write_5m: Count,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub latency_ms: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rate_limit: Option<ProviderRateLimit>,
    pub partial_turn: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ContextWindow {
    pub used: u64,
    pub size: u64,
}

impl TurnUsage {
    /// An exact counter across all requests in this report (one for a vendor aggregate).
    #[must_use]
    pub fn exact(&self, count: Count) -> Option<u64> {
        count
            .tokens
            .filter(|_| count.complete_reports == self.responses.unwrap_or(1))
    }

    pub fn label(&self) -> String {
        let expected = self.responses.unwrap_or(1);
        if ![self.input, self.output, self.cache_read, self.cache_write]
            .iter()
            .any(|p| p.tokens.is_some())
        {
            return self.context.map_or_else(
                || "Tokens · usage not reported".into(),
                |g| format!("Context · {} of {} tokens", g.used, g.size),
            );
        }
        let mut text = format!(
            "Tokens · {} in · {} out · {} cache read · {} cache write",
            self.input.display(expected),
            self.output.display(expected),
            self.cache_read.display(expected),
            self.cache_write.display(expected)
        );
        if let Some(r) = self.reasoning.tokens.filter(|&n| n > 0) {
            use std::fmt::Write as _;
            let _ = write!(text, " · {r} reasoning");
        }
        if let Some(g) = self.context {
            use std::fmt::Write as _;
            let _ = write!(text, " · context {} / {}", g.used, g.size);
        }
        if self.partial_turn {
            text.push_str(" · partial turn");
        }
        text
    }

    pub fn from_metadata(result: &Value) -> Option<Self> {
        if let Some(raw) = result["_meta"].get(META) {
            let report: Self = serde_json::from_value(raw.clone()).ok()?;
            let expected = report.responses.unwrap_or(1);
            return (expected > 0
                && [
                    report.input,
                    report.output,
                    report.cache_read,
                    report.cache_write,
                    report.reasoning,
                    report.cache_write_1h,
                    report.cache_write_5m,
                ]
                .iter()
                .all(|c| {
                    c.complete_reports <= c.reports
                        && c.reports <= expected
                        && c.tokens.is_some() == (c.reports > 0)
                }))
            .then_some(report);
        }
        let old = &result["_meta"]["tinyeditor/cacheUsage"];
        let responses = old["responses"].as_u64().filter(|n| *n > 0)?;
        let counter = |tokens: &str, reports: &str| {
            let mut count = Count::default();
            if let (Some(v), Some(n)) = (
                old[tokens].as_u64(),
                old[reports].as_u64().filter(|n| *n > 0 && *n <= responses),
            ) {
                count = Count {
                    tokens: Some(v),
                    reports: n,
                    complete_reports: n,
                };
            }
            count
        };
        Some(Self {
            responses: Some(responses),
            cache_read: counter("reportedReadTokens", "readReports"),
            cache_write: counter("reportedWriteTokens", "writeReports"),
            ..Self::default()
        })
    }

    /// The window gauge to show: the stated one, else the last prompt with no window.
    #[must_use]
    pub fn gauge(&self) -> Option<(u64, Option<u64>)> {
        self.context
            .map(|c| (c.used, Some(c.size)))
            .or_else(|| self.last_prompt.map(|used| (used, None)))
    }

    pub fn cache_metadata(&self) -> Option<Value> {
        let responses = self.responses?;
        (self.cache_read.tokens.is_some() || self.cache_write.tokens.is_some()).then(|| {
            json!({
                "responses": responses,
                "reportedReadTokens": self.cache_read.tokens,
                "readReports": self.cache_read.reports,
                "reportedWriteTokens": self.cache_write.tokens,
                "writeReports": self.cache_write.reports,
            })
        })
    }

    /// Adds `other`'s counters. The gauge (`context`, `last_prompt`) stays this usage's: a
    /// subagent's prompt lives in its own window.
    pub fn merge(&mut self, other: &Self) {
        if let Some(r) = other.responses {
            self.responses = Some(self.responses.unwrap_or(0).saturating_add(r));
        }
        self.input.merge(other.input);
        self.output.merge(other.output);
        self.cache_read.merge(other.cache_read);
        self.cache_write.merge(other.cache_write);
        self.reasoning.merge(other.reasoning);
        self.cache_write_1h.merge(other.cache_write_1h);
        self.cache_write_5m.merge(other.cache_write_5m);
        if let Some(ms) = other.latency_ms {
            self.latency_ms = Some(self.latency_ms.unwrap_or(0).saturating_add(ms));
        }
        if other.rate_limit.is_some() {
            self.rate_limit.clone_from(&other.rate_limit);
        }
        self.partial_turn |= other.partial_turn;
    }

    pub(crate) fn attach(&self, result: &mut Value) {
        result["_meta"][META] = json!(self);
        if let Some(cache) = self.cache_metadata() {
            result["_meta"]["tinyeditor/cacheUsage"] = cache;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn older_peer_partial_cache_usage_does_not_claim_token_totals() {
        let old = json!({"_meta":{"tinyeditor/cacheUsage":{"responses":3,"readReports":2,"reportedReadTokens":0,"writeReports":0,"reportedWriteTokens":0}}});
        let report = TurnUsage::from_metadata(&old).unwrap();
        assert_eq!(
            report.label(),
            "Tokens · — in · — out · ≥0 cache read · — cache write"
        );
        let mut bad = json!({"_meta":{}});
        report.attach(&mut bad);
        bad["_meta"][META]["cacheRead"]["reports"] = json!(10);
        assert!(TurnUsage::from_metadata(&bad).is_none());
    }
}
