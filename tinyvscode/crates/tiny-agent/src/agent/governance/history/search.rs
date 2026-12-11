//! Chat titles the user chose, and bounded case-insensitive search across a workspace's chats.
use std::time::SystemTime;

use anyhow::{Result, ensure};
use serde_json::{Value, json};

use super::{History, Message};

/// Journal display event that holds a title the user gave the chat (zero model context bytes).
const TITLE_RECEIPT: &str = "_tinyeditor/session_title";
const MAX_TITLE_CHARS: usize = 80;
const SNIPPET_CHARS: usize = 120;
/// Message text one search reads at most; chats past it are reported as `unsearched`.
const SEARCH_BYTES: usize = 64 << 20;

/// The title a rename stored, newest first.
pub(super) fn custom_title(rows: &[Message]) -> Option<&str> {
    rows.iter().rev().find_map(|row| match row {
        Message::ToolExchange { rows, display } if rows.is_empty() => display
            .iter()
            .rev()
            .find(|event| event["sessionUpdate"] == TITLE_RECEIPT)
            .and_then(|event| event["title"].as_str()),
        _ => None,
    })
}

/// A chat title fit for the listing: no control characters, at most 80 characters.
pub(in crate::agent) fn clean_title(title: &str) -> String {
    title
        .chars()
        .filter(|c| !c.is_control())
        .take(MAX_TITLE_CHARS)
        .collect::<String>()
        .trim()
        .to_owned()
}

/// The journal row that renames a chat to `title`.
pub(in crate::agent) fn title_receipt(title: &str) -> Message {
    Message::ToolExchange {
        rows: vec![],
        display: vec![json!({"sessionUpdate": TITLE_RECEIPT, "title": clean_title(title)})].into(),
    }
}

fn snippet(text: &str, at: usize) -> String {
    let chars: Vec<char> = text.chars().collect();
    let start = at.saturating_sub(SNIPPET_CHARS / 3);
    let end = (start + SNIPPET_CHARS).min(chars.len());
    let body: String = chars[start..end]
        .iter()
        .map(|c| if c.is_control() { ' ' } else { *c })
        .collect();
    let lead = if start > 0 { "…" } else { "" };
    let tail = if end < chars.len() { "…" } else { "" };
    format!("{lead}{}{tail}", body.trim())
}

/// Occurrences of `needle` (lowercase) in `text`, and the char index of the first one.
fn hits(text: &str, needle: &[char]) -> (usize, Option<usize>) {
    let lower: Vec<char> = text.chars().flat_map(char::to_lowercase).collect();
    if lower.len() != text.chars().count() {
        // Case folding changed the length; positions then refer to the folded text.
        let count = lower.windows(needle.len()).filter(|w| *w == needle).count();
        return (count, None);
    }
    let mut first = None;
    let mut count = 0;
    for (i, window) in lower.windows(needle.len()).enumerate() {
        if window == needle {
            count += 1;
            first.get_or_insert(i);
        }
    }
    (count, first)
}

impl History {
    /// Chats of `cwd` whose title or messages contain `query` (case-insensitive), newest first,
    /// at most `limit`. Chats beyond the result or byte budget are counted in `unsearched`.
    pub(in crate::agent) fn search(&self, cwd: &str, query: &str, limit: usize) -> Result<Value> {
        let needle: Vec<char> = query.trim().chars().flat_map(char::to_lowercase).collect();
        ensure!(!needle.is_empty(), "Type something to search for");
        let mut chats: Vec<(SystemTime, String, String)> = Vec::new();
        for id in self.journal_ids()? {
            let Ok((file, modified)) = self.reader(&id) else {
                continue;
            };
            let Ok(listing) = self.listing_from(&id, file) else {
                continue;
            };
            if listing["cwd"] == cwd {
                let title = listing["title"].as_str().unwrap_or_default().to_owned();
                chats.push((modified, id, title));
            }
        }
        chats.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| b.1.cmp(&a.1)));
        let (mut results, mut read, mut unsearched) = (Vec::new(), 0usize, 0u64);
        for (_, id, title) in chats {
            if results.len() >= limit || read >= SEARCH_BYTES {
                unsearched += 1;
                continue;
            }
            let Ok((rows, _, _)) = self.load(&id, cwd) else {
                unsearched += 1;
                continue;
            };
            let spoken = rows.iter().filter(|row| {
                matches!(
                    row,
                    Message::User(_) | Message::UserMedia { .. } | Message::Assistant(_)
                )
            });
            let texts = std::iter::once(title.as_str()).chain(spoken.map(|row| row.parts().1));
            let (mut matches, mut shown) = (0usize, None);
            for text in texts {
                read += text.len();
                let (count, first) = hits(text, &needle);
                matches += count;
                if shown.is_none() && count > 0 {
                    shown = Some(snippet(text, first.unwrap_or(0)));
                }
            }
            if let Some(snippet) = shown {
                results.push(json!({"sessionId": id, "title": title, "snippet": snippet, "matches": matches}));
            }
        }
        Ok(json!({"query": query, "results": results, "unsearched": unsearched}))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn journal() -> (tempfile::TempDir, History) {
        let scratch = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../../.octocode/tmp/tiny-direct-tests");
        std::fs::create_dir_all(&scratch).unwrap();
        let dir = tempfile::tempdir_in(scratch).unwrap();
        let history = History(dir.path().to_owned(), None);
        history.prepare().unwrap();
        (dir, history)
    }

    #[test]
    fn search_matches_titles_and_messages_case_insensitively_within_its_workspace() {
        let (_dir, history) = journal();
        let chat = |id: &str, cwd: &str, user: &str, reply: &str| {
            let rows = [Message::User(user.into()), Message::Assistant(reply.into())];
            history.write(id, cwd, &rows, false, "m").unwrap();
        };
        chat(
            "direct-a",
            "/ws",
            "Fix the Ledger rounding",
            "Done: ledger.rs:12 rounds half-even.",
        );
        chat("direct-b", "/ws", "Write docs", "Nothing about it here.");
        chat("direct-c", "/other", "ledger elsewhere", "ledger");
        let found = history.search("/ws", "LEDGER", 10).unwrap();
        let results = found["results"].as_array().unwrap();
        assert_eq!(results.len(), 1, "{found}");
        assert_eq!(results[0]["sessionId"], "direct-a");
        assert_eq!(results[0]["matches"], 3, "title, prompt and reply");
        assert!(results[0]["snippet"].as_str().unwrap().contains("Ledger"));
        assert_eq!(found["unsearched"], 0);
        chat("direct-d", "/ws", "ledger again", "ok");
        let capped = history.search("/ws", "ledger", 1).unwrap();
        assert_eq!(capped["results"].as_array().unwrap().len(), 1);
        assert!(capped["unsearched"].as_u64().unwrap() >= 1, "{capped}");
        assert!(history.search("/ws", "  ", 5).is_err());
    }

    #[test]
    fn a_stored_title_wins_over_the_first_prompt_and_survives_later_writes() {
        let (_dir, history) = journal();
        let mut rows = vec![Message::User("long first prompt".into())];
        history.write("direct-t", "/ws", &rows, false, "m").unwrap();
        rows.push(title_receipt("Ledger\nwork"));
        rows.push(Message::Assistant("reply".into()));
        history.write("direct-t", "/ws", &rows, false, "m").unwrap();
        let listed = history.list("/ws").unwrap();
        assert_eq!(listed["sessions"][0]["title"], "Ledgerwork");
        let (loaded, _, _) = history.load("direct-t", "/ws").unwrap();
        assert_eq!(custom_title(&loaded), Some("Ledgerwork"));
        assert_eq!(
            crate::direct::compact::projection(&loaded)
                .iter()
                .map(Message::context_bytes)
                .sum::<usize>(),
            "long first prompt".len() + "reply".len(),
            "a title costs no model context"
        );
    }
}
