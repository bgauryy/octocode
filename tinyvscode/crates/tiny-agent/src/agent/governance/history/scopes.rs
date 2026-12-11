//! Chats of this workspace saved in other scopes (another account, or a folder written before
//! history was keyed by workspace alone). They are listed beside this scope's own, and opening
//! one copies its newest version here, so a chat continues on whichever profile opens it.
use super::History;
use crate::agent::{Message, Wire};
use anyhow::Result;
use serde_json::Value;
use std::fmt::Write as _;
use std::{collections::BTreeMap, fs, path::PathBuf, time::SystemTime};

impl History {
    /// Every other scope under the shared history root (`<root>/<workspace>/<scope>`).
    fn foreign_scopes(&self) -> Vec<History> {
        let Some(top) = self.0.parent().and_then(std::path::Path::parent) else {
            return Vec::new();
        };
        let mut scopes: Vec<PathBuf> = fs::read_dir(top)
            .into_iter()
            .flatten()
            .flatten()
            .filter(|entry| entry.file_type().is_ok_and(|kind| kind.is_dir()))
            .flat_map(|workspace| {
                fs::read_dir(workspace.path())
                    .into_iter()
                    .flatten()
                    .flatten()
            })
            .filter(|entry| entry.file_type().is_ok_and(|kind| kind.is_dir()))
            .map(|entry| entry.path())
            .filter(|path| *path != self.0)
            .collect();
        scopes.sort();
        scopes.into_iter().map(|path| History(path, None)).collect()
    }

    /// The newest listing of each of this workspace's chats in other scopes, with its scope.
    fn foreign_copies(&self, cwd: &str) -> BTreeMap<String, (Value, SystemTime, History)> {
        let mut copies: BTreeMap<String, (Value, SystemTime, History)> = BTreeMap::new();
        for scope in self.foreign_scopes() {
            let Ok(ids) = scope.journal_ids() else {
                continue;
            };
            for id in ids.into_iter().filter(|id| id.starts_with("direct-")) {
                let Ok((listing, modified)) = scope.cached_listing(&id) else {
                    continue;
                };
                if listing["cwd"] != cwd || !listing["title"].is_string() {
                    continue;
                }
                if copies
                    .get(&id)
                    .is_none_or(|(_, newest, _)| *newest < modified)
                {
                    copies.insert(id, (listing, modified, History(scope.0.clone(), None)));
                }
            }
        }
        copies
    }

    /// This workspace's chats in other scopes: their newest listing and its time.
    pub(super) fn foreign_listings(&self, cwd: &str) -> BTreeMap<String, (Value, SystemTime)> {
        self.foreign_copies(cwd)
            .into_iter()
            .map(|(id, (listing, modified, _))| (id, (listing, modified)))
            .collect()
    }

    /// Copies chat `id` here from another scope when that copy is newer than this scope's
    /// (or this scope has none). The caller holds this scope's lock for `id`.
    pub fn adopt(&self, id: &str, cwd: &str, wire: Wire, default_model: &str) -> Result<()> {
        self.path(id)?;
        let Some((listing, modified, scope)) = self.foreign_copies(cwd).remove(id) else {
            return Ok(());
        };
        if self
            .cached_listing(id)
            .is_ok_and(|(_, own)| own >= modified)
        {
            return Ok(());
        }
        let (mut rows, pending, model) = scope.load(id, cwd)?;
        if listing["wire"].as_str() != Some(wire.tag()) {
            replay_as_text(&mut rows, wire);
        }
        self.write(
            id,
            cwd,
            &rows,
            pending,
            model.as_deref().unwrap_or(default_model),
        )
    }

    /// Loads chat `id`; tool rounds another wire recorded here come back as text.
    pub fn load_for(
        &self,
        id: &str,
        cwd: &str,
        wire: Wire,
    ) -> Result<(Vec<Message>, bool, Option<String>)> {
        let (mut rows, pending, model) = self.load(id, cwd)?;
        let recorded = self
            .cached_listing(id)
            .ok()
            .and_then(|(listing, _)| listing["wire"].as_str().map(str::to_owned));
        if recorded.is_some_and(|tag| tag != wire.tag()) {
            replay_as_text(&mut rows, wire);
        }
        Ok((rows, pending, model))
    }
}

/// Tool rounds carry each wire's own call and result rows, which another wire rejects. Each
/// round becomes one assistant row naming its calls and one user row with their visible
/// results, taken from the round's display events. The display itself stays for the chat view,
/// plan and permission replay, and every message keeps its index (checkpoints count them).
pub(super) fn replay_as_text(rows: &mut [Message], wire: Wire) {
    for message in rows {
        if let Message::ToolExchange { rows, display } = message
            && !rows.is_empty()
        {
            let (calls, results) = summarize(display);
            *rows = vec![
                wire.text_row(
                    "assistant",
                    &format!("Tool calls made earlier on another provider:\n{calls}"),
                ),
                wire.text_row("user", &format!("Their results:\n{results}")),
            ];
        }
    }
}

fn summarize(display: &[Value]) -> (String, String) {
    let mut calls = String::new();
    let mut results = String::new();
    for event in display {
        let title = event["title"]
            .as_str()
            .or_else(|| event["name"].as_str())
            .unwrap_or("tool");
        match event["sessionUpdate"].as_str() {
            Some("tool_call") => {
                let _ = write!(calls, "- {title}");
                if !event["rawInput"].is_null() {
                    let _ = write!(calls, " {}", event["rawInput"]);
                }
                calls.push('\n');
            }
            Some("tool_call_update")
                if matches!(event["status"].as_str(), Some("completed" | "failed")) =>
            {
                let text: Vec<&str> = event["content"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(|block| block.pointer("/content/text").and_then(Value::as_str))
                    .collect();
                let text = if text.is_empty() {
                    "(output not shown in the chat)".to_owned()
                } else {
                    text.join("\n")
                };
                let _ = writeln!(
                    results,
                    "- {title} ({}): {text}",
                    event["status"].as_str().unwrap_or_default()
                );
            }
            _ => {}
        }
    }
    if calls.is_empty() {
        calls.push_str("(not recorded)\n");
    }
    if results.is_empty() {
        results.push_str("(not recorded)\n");
    }
    (calls, results)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn other_scopes_are_listed_and_a_moved_chat_replays_tool_rounds_as_text() {
        let base = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../../.octocode/tmp/tiny-direct-tests");
        fs::create_dir_all(&base).unwrap();
        let top = tempfile::tempdir_in(base).unwrap();
        let scope = |workspace: &str, account: &str, wire: Wire| {
            let history = History(top.path().join(workspace).join(account), Some(wire.tag()));
            history.prepare().unwrap();
            history
        };
        let openai = scope("legacy-profile-hash", "a", Wire::OpenAiChat);
        let gemini = scope("workspace", "b", Wire::GeminiGenerateContent);
        let rows = vec![
            Message::User("fix it".into()),
            Message::ToolExchange {
                rows: vec![json!({"role":"assistant","tool_calls":[{"id":"c1"}]})],
                display: vec![
                    json!({"sessionUpdate":"tool_call","title":"Read file","rawInput":{"path":"a.rs"}}),
                    json!({"sessionUpdate":"tool_call_update","title":"Read file","status":"completed",
                        "content":[{"type":"content","content":{"type":"text","text":"fn a() {}"}}]}),
                ]
                .into(),
            },
            Message::Assistant("done".into()),
        ];
        openai
            .write("direct-1", "/ws", &rows, false, "gpt")
            .unwrap();
        openai
            .write("direct-2", "/other", &rows, false, "gpt")
            .unwrap();

        let listed = gemini.list("/ws").unwrap();
        let ids: Vec<_> = listed["sessions"]
            .as_array()
            .unwrap()
            .iter()
            .map(|row| row["sessionId"].as_str().unwrap())
            .collect();
        assert_eq!(ids, ["direct-1"]);

        gemini
            .adopt("direct-1", "/ws", Wire::GeminiGenerateContent, "gem")
            .unwrap();
        let (moved, _, model) = gemini
            .load_for("direct-1", "/ws", Wire::GeminiGenerateContent)
            .unwrap();
        assert_eq!(moved.len(), rows.len());
        assert_eq!(model.as_deref(), Some("gpt"));
        let Message::ToolExchange {
            rows: replay,
            display,
        } = &moved[1]
        else {
            panic!("tool round kept its place");
        };
        assert_eq!(display.len(), 2);
        assert!(replay.iter().all(|row| row["parts"][0]["text"].is_string()));
        assert!(replay[1].to_string().contains("fn a() {}"));
        // Its own copy is now the newest: a stale foreign copy never overwrites it.
        gemini
            .write("direct-1", "/ws", &moved, false, "gem")
            .unwrap();
        gemini
            .adopt("direct-1", "/ws", Wire::GeminiGenerateContent, "gem")
            .unwrap();
        assert_eq!(
            gemini.load("direct-1", "/ws").unwrap().2.as_deref(),
            Some("gem")
        );
    }
}
