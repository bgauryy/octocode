//! One CLI turn's usage, put together from whatever the CLI reports: the turn's own total when
//! it states one, else its requests added up, else the change of a whole-conversation total
//! since the previous turn. The last request's prompt against the window the CLI states is the
//! context gauge; a CLI that states no window gives a gauge without a size.
use super::{Event, Report, Scope, Usage};

/// What a turn's usage covers.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Span {
    Turn,
    /// The conversation so far: the CLI counts only that and no earlier total is known.
    Session,
}

/// The last request's whole prompt and the context window, when the CLI states it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Gauge {
    pub used: u64,
    pub size: Option<u64>,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Tally {
    turn: Option<Usage>,
    /// Each request once: a CLI that repeats a request's report (Claude per content block,
    /// Antigravity per step state) replaces it.
    requests: Vec<Report>,
    session: Option<Usage>,
    /// The conversation total the previous turn ended at.
    baseline: Option<Usage>,
    windows: Vec<(String, u64)>,
}

impl Tally {
    /// A new turn of the conversation `previous` ended: its conversation total and the windows
    /// it learned carry over.
    #[must_use]
    pub fn after(previous: Option<&Self>) -> Self {
        Self {
            baseline: previous.and_then(|p| p.session.or(p.baseline)),
            windows: previous.map(|p| p.windows.clone()).unwrap_or_default(),
            ..Self::default()
        }
    }

    /// Takes a usage or window event. `false` for any other event.
    pub fn take(&mut self, event: &Event) -> bool {
        match event {
            Event::Usage(report) => match report.scope {
                Scope::Turn => self.turn = Some(report.usage),
                Scope::Session => self.session = Some(report.usage),
                Scope::Request => match self
                    .requests
                    .iter_mut()
                    .find(|seen| seen.id.is_some() && seen.id == report.id)
                {
                    Some(seen) => *seen = report.clone(),
                    None => self.requests.push(report.clone()),
                },
            },
            Event::Window { model, size } => {
                self.windows.retain(|(known, _)| known != model);
                self.windows.push((model.clone(), *size));
            }
            _ => return false,
        }
        true
    }

    /// The turn's tokens, or the conversation's when no earlier total is known to subtract.
    #[must_use]
    pub fn usage(&self) -> Option<(Usage, Span)> {
        if let Some(turn) = self.turn {
            return Some((turn, Span::Turn));
        }
        if let Some(sum) = self.requests.iter().map(|r| r.usage).reduce(|a, b| a + b) {
            return Some((sum, Span::Turn));
        }
        let session = self.session?;
        Some(
            self.baseline
                .and_then(|base| since(session, base))
                .map_or((session, Span::Session), |turn| (turn, Span::Turn)),
        )
    }

    /// The last request's prompt against the window of its model (or the only window known).
    #[must_use]
    pub fn gauge(&self) -> Option<Gauge> {
        let last = self.requests.last()?;
        let size = self
            .windows
            .iter()
            .find(|(model, _)| last.model.as_deref() == Some(model.as_str()))
            .or_else(|| {
                self.windows
                    .first()
                    .filter(|_| last.model.is_none() && self.windows.len() == 1)
            })
            .map(|(_, size)| *size);
        Some(Gauge {
            used: last.usage.input,
            size,
        })
    }
}

/// `total - base` field by field; `None` when a counter went down (another conversation, or a
/// CLI that reports per turn after all).
fn since(total: Usage, base: Usage) -> Option<Usage> {
    // An absent baseline counter gives no turn delta for that counter.
    let delta = |now: Option<u64>, before: Option<u64>| match (now, before) {
        (Some(now), Some(before)) => now.checked_sub(before).map(Some),
        _ => Some(None),
    };
    Some(Usage {
        input: total.input.checked_sub(base.input)?,
        cached: delta(total.cached, base.cached)?,
        cache_write: delta(total.cache_write, base.cache_write)?,
        output: total.output.checked_sub(base.output)?,
        cost_usd: None,
    })
}
