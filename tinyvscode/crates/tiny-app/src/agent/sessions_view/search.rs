//! Search inside the open chat's messages, off the UI thread and bounded: the list shows each
//! hit as a snippet beside the sessions whose titles match.
use std::sync::{Arc, OnceLock};

use crate::agent::acp::ChatEntry;

/// The most text one search reads.
const BUDGET: usize = 4 << 20;
/// The most hits shown.
const HITS: usize = 20;
/// Characters kept on each side of a hit.
const SIDE: usize = 60;

#[derive(Default)]
pub(super) struct BodySearch {
    query: String,
    rows: usize,
    found: Option<Arc<OnceLock<Vec<String>>>>,
}

fn text(entry: &ChatEntry) -> Option<&str> {
    match entry {
        ChatEntry::User(text)
        | ChatEntry::Agent { text, .. }
        | ChatEntry::Thought { text, .. }
        | ChatEntry::Continuation { text, .. }
        | ChatEntry::Note { text, .. } => Some(text),
        ChatEntry::Tool(tool) => Some(&tool.title),
        ChatEntry::Plan { .. } | ChatEntry::Image(_) => None,
    }
}

/// A line around the first match of `needle` (lowercased) in `text`.
fn snippet(text: &str, needle: &str) -> Option<String> {
    let lower = text.to_lowercase();
    let at = lower.find(needle)?;
    // Lowercasing can change byte lengths; map the hit back by characters.
    let hit = lower[..at].chars().count();
    let chars: Vec<char> = text.chars().collect();
    let start = hit.saturating_sub(SIDE);
    let end = (hit + needle.chars().count() + SIDE).min(chars.len());
    let body: String = chars[start..end]
        .iter()
        .map(|c| if c.is_whitespace() { ' ' } else { *c })
        .collect();
    let lead = if start > 0 { "…" } else { "" };
    let tail = if end < chars.len() { "…" } else { "" };
    Some(format!("{lead}{}{tail}", body.trim()))
}

/// Every hit, in order, within the budget.
pub(super) fn search(texts: &[String], query: &str) -> Vec<String> {
    let needle = query.trim().to_lowercase();
    if needle.is_empty() {
        return Vec::new();
    }
    texts
        .iter()
        .filter_map(|text| snippet(text, &needle))
        .take(HITS)
        .collect()
}

impl BodySearch {
    /// Starts a search when the query or the chat changed; the result arrives on a worker.
    pub(super) fn update(&mut self, ctx: &egui::Context, query: &str, entries: &[ChatEntry]) {
        if query == self.query && entries.len() == self.rows {
            return;
        }
        query.clone_into(&mut self.query);
        self.rows = entries.len();
        self.found = None;
        if query.trim().is_empty() {
            return;
        }
        let mut read = 0;
        let texts: Vec<String> = entries
            .iter()
            .filter_map(text)
            .take_while(|text| {
                read += text.len();
                read <= BUDGET
            })
            .map(str::to_owned)
            .collect();
        let (found, out, repaint) = (Arc::new(OnceLock::new()), query.to_owned(), ctx.clone());
        let result = Arc::clone(&found);
        let spawned = std::thread::Builder::new()
            .name("chat-search".into())
            .spawn(move || {
                let _ = result.set(search(&texts, &out));
                repaint.request_repaint();
            });
        if spawned.is_ok() {
            self.found = Some(found);
        }
    }

    /// The hits in the open chat, once the worker is done.
    pub(super) fn hits(&self) -> Option<&[String]> {
        self.found.as_ref()?.get().map(Vec::as_slice)
    }
}

/// The agent's search of every chat of the workspace (`tinyeditor/sessionSearch`). A query
/// goes once it has rested for [`REST`], so typing does not send one request per letter.
#[derive(Default)]
pub(super) struct AgentSearch {
    typed: String,
    since: Option<std::time::Instant>,
    asked: String,
    pub(super) hits: Vec<tiny_core::agent::acp::SessionHit>,
    pub(super) unsearched: u64,
    pub(super) answered: Option<String>,
    pub(super) error: Option<String>,
}

/// How long a query rests before the agent is asked.
pub(super) const REST: std::time::Duration = std::time::Duration::from_millis(250);
/// The most chats one search returns.
pub(super) const LIMIT: usize = 50;

impl AgentSearch {
    /// The query to send now, once it has rested and differs from the last one sent.
    pub(super) fn due(&mut self, query: &str, now: std::time::Instant) -> Option<String> {
        let query = query.trim();
        if query != self.typed {
            query.clone_into(&mut self.typed);
            self.since = Some(now);
            self.hits.clear();
            self.unsearched = 0;
            self.answered = None;
            self.error = None;
            self.asked.clear();
            return None;
        }
        let rested = self
            .since
            .is_some_and(|since| now.duration_since(since) >= REST);
        (rested && !query.is_empty() && query != self.asked).then(|| {
            query.clone_into(&mut self.asked);
            query.to_owned()
        })
    }

    /// Whether a query typed but not yet sent still waits.
    pub(super) fn waiting(&self) -> bool {
        !self.typed.is_empty() && self.typed != self.asked
    }

    /// The agent's answer for `query`; an answer to an older query is dropped.
    pub(super) fn answer(
        &mut self,
        query: &str,
        hits: Result<Vec<tiny_core::agent::acp::SessionHit>, String>,
        unsearched: u64,
    ) {
        if query == self.asked && query == self.typed {
            match hits {
                Ok(hits) => {
                    self.hits = hits;
                    self.unsearched = unsearched;
                    self.error = None;
                }
                Err(error) => {
                    self.hits.clear();
                    self.unsearched = 0;
                    self.error = Some(error);
                }
            }
            self.answered = Some(query.to_owned());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{AgentSearch, HITS, REST, search, snippet};

    #[test]
    fn a_query_goes_to_the_agent_once_it_rests_and_old_answers_are_dropped() {
        let start = std::time::Instant::now();
        let mut agent = AgentSearch::default();
        assert_eq!(agent.due("rel", start), None);
        assert_eq!(agent.due("release", start), None, "still typing");
        assert!(agent.waiting());
        assert_eq!(agent.due("release", start + REST), Some("release".into()));
        assert_eq!(agent.due("release", start + REST * 2), None, "asked once");
        agent.answer("rel", Ok(Vec::new()), 3);
        assert!(
            agent.answered.is_none(),
            "an older query's answer is dropped"
        );
        agent.answer("release", Ok(Vec::new()), 2);
        assert_eq!(
            (agent.answered.as_deref(), agent.unsearched),
            (Some("release"), 2)
        );
        assert_eq!(agent.due("build", start + REST * 3), None);
        agent.answer("release", Err("outdated failure".into()), 0);
        assert!(agent.hits.is_empty() && agent.answered.is_none() && agent.error.is_none());
        assert_eq!(agent.due("build", start + REST * 4), Some("build".into()));
        agent.answer("build", Err("agent disconnected".into()), 0);
        assert_eq!(agent.answered.as_deref(), Some("build"));
        assert_eq!(agent.error.as_deref(), Some("agent disconnected"));
        assert_eq!(agent.due("", start + REST * 5), None);
        assert!(agent.error.is_none());
    }

    #[test]
    fn a_hit_shows_with_its_surroundings_and_hits_stay_bounded() {
        let text = format!("{}needle in the stack{}", "a".repeat(100), "b".repeat(100));
        let hit = snippet(&text, "needle").unwrap();
        assert!(hit.starts_with('…') && hit.ends_with('…') && hit.contains("needle in the"));
        assert_eq!(
            snippet("Line one\nNEEDLE two", "needle").unwrap(),
            "Line one NEEDLE two"
        );
        let texts = vec!["find me".to_owned(); HITS + 5];
        assert_eq!(search(&texts, "FIND").len(), HITS);
        assert!(search(&texts, "  ").is_empty());
        assert!(search(&texts, "absent").is_empty());
    }
}
