//! Codex publishes cumulative thread totals plus one last-response breakdown. Establish the
//! turn baseline once so repeated notifications and older turns cannot inflate the receipt.
//! The last response's `inputTokens` (cached part included) against `modelContextWindow` is the
//! window gauge.
use super::{Bridge, Output, To, fail, reply};
use crate::usage::{Count, TurnUsage};
use serde_json::{Value, json};

#[derive(Clone, Copy)]
pub(super) struct Totals([Option<u64>; 4]);
impl Totals {
    pub(super) const ZERO: Self = Self([Some(0); 4]);
    fn parse(v: &Value) -> Self {
        Self(
            [
                "inputTokens",
                "outputTokens",
                "cachedInputTokens",
                "cacheWriteInputTokens",
            ]
            .map(|k| v[k].as_u64()),
        )
    }
}
pub(super) struct Meter {
    baseline: Totals,
    known_start: [bool; 4],
    latest: Option<Totals>,
    /// The last response's prompt and the window Codex states.
    gauge: (Option<u64>, Option<u64>),
}
impl Meter {
    pub(super) fn new(baseline: Option<Totals>) -> Self {
        let baseline = baseline.unwrap_or(Totals([None; 4]));
        Self {
            known_start: baseline.0.map(|n| n.is_some()),
            baseline,
            latest: None,
            gauge: (None, None),
        }
    }
    pub(super) fn observe(&mut self, notification: &Value) {
        let totals = Totals::parse(&notification["total"]);
        let last = Totals::parse(&notification["last"]);
        if !totals.0.iter().any(Option::is_some) {
            return;
        }
        if let Some(used) = last.0[0] {
            self.gauge = (
                Some(used),
                notification["modelContextWindow"]
                    .as_u64()
                    .filter(|size| *size > 0),
            );
        }
        for (i, base) in self.baseline.0.iter_mut().enumerate() {
            // A resumed thread may have a long lifetime. The first observed response
            // gives a lower bound, even if earlier notifications in this turn were missed.
            if base.is_none()
                || self.latest.is_some_and(|previous| {
                    totals.0[i]
                        .zip(previous.0[i])
                        .is_some_and(|(new, old)| new < old)
                })
                || totals.0[i].zip(*base).is_some_and(|(new, old)| new < old)
            {
                *base = totals.0[i]
                    .zip(last.0[i])
                    .and_then(|(all, part)| all.checked_sub(part));
                self.known_start[i] = false;
            }
        }
        self.latest = Some(totals);
    }
    fn report(&self, partial: bool) -> Option<TurnUsage> {
        let latest = self.latest?;
        let counts: [Count; 4] = std::array::from_fn(|i| {
            let mut count = Count::default();
            count.add(
                latest.0[i]
                    .zip(self.baseline.0[i])
                    .and_then(|(all, start)| all.checked_sub(start)),
                self.known_start[i],
            );
            count
        });
        let [input, output, cache_read, cache_write] = counts;
        Some(TurnUsage {
            input,
            output,
            cache_read,
            cache_write,
            partial_turn: partial,
            last_prompt: self.gauge.0,
            context: self
                .gauge
                .0
                .zip(self.gauge.1)
                .map(|(used, size)| crate::usage::ContextWindow { used, size }),
            ..Default::default()
        })
    }
}

impl Bridge {
    pub(super) fn complete(&mut self, thread: &str, p: &Value) -> Output {
        let turn = self.turns.remove(thread).expect("matching Codex turn");
        if let Some(bound) = self.threads.get_mut(thread) {
            bound.last_usage = (p["turn"]["status"] == "completed")
                .then_some(turn.usage.latest)
                .flatten();
        }
        let mut out = Vec::new();
        self.approvals.retain(|_, a| {
            if a.thread == thread {
                out.push((
                    To::Server,
                    json!({"id":a.id,"result":{"decision":"decline"}}),
                ));
                false
            } else {
                true
            }
        });
        let status = p["turn"]["status"].as_str();
        let mut result = match status {
            Some("completed") => json!({"stopReason":"end_turn"}),
            Some("interrupted") => json!({"stopReason":"cancelled"}),
            _ => {
                if let Some(report) = turn.usage.report(true) {
                    let mut update = json!({"sessionUpdate":crate::usage::HISTORY_UPDATE});
                    report.attach(&mut update);
                    out.push(super::display::notify(thread, &update));
                }
                out.extend(fail(&turn.id, "Codex turn failed"));
                return out;
            }
        };
        if let Some(report) = turn.usage.report(status != Some("completed")) {
            report.attach(&mut result);
        }
        out.extend(reply(&turn.id, result));
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn event(total: u64, last: u64) -> Value {
        json!({"total":{"inputTokens":total,"cachedInputTokens":0,"outputTokens":total/2,"reasoningOutputTokens":total/3},
               "last":{"inputTokens":last,"cachedInputTokens":0,"outputTokens":last/2,"reasoningOutputTokens":last/3}})
    }
    #[test]
    fn lifetime_totals_never_become_resumed_turn_spend_and_duplicates_are_idempotent() {
        let mut resumed = Meter::new(None);
        resumed.observe(&event(110, 10));
        resumed.observe(&event(130, 20));
        resumed.observe(&event(130, 20));
        let r = resumed.report(false).unwrap();
        assert_eq!(r.input.tokens, Some(30));
        assert!(r.label().contains("≥30 in · ≥15 out"));
        assert_eq!(r.cache_write.tokens, None);
        // The gauge is the last response, not the turn: 20 of no stated window.
        assert_eq!(r.gauge(), Some((20, None)));
        let mut next = Meter::new(resumed.latest);
        next.observe(&event(170, 40));
        assert!(
            next.report(false)
                .unwrap()
                .label()
                .contains("40 in · 20 out · 0 cache read")
        );
        let mut sized = event(200, 48);
        sized["modelContextWindow"] = json!(200);
        next.observe(&sized);
        let gauge = next.report(false).unwrap();
        assert_eq!(gauge.gauge(), Some((48, Some(200))));
        next.observe(&event(15, 6)); // upstream counter reset
        assert!(next.report(true).unwrap().label().contains("≥6 in"));
    }
}
