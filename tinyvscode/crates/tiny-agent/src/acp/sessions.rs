//! Cross-chat history calls of Tiny Agent: search every chat of the workspace and rename one.
use super::{AcpClient, AcpEvent, PendingKind};
use anyhow::{Result, ensure};
use serde_json::{Value, json};

/// One chat that matched a search.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct SessionHit {
    pub session_id: String,
    pub title: String,
    /// About 120 characters around the first match.
    pub snippet: String,
    pub matches: u64,
}

impl AcpClient {
    /// Searches the titles and messages of this workspace's chats (agents advertising
    /// `tinyeditor/sessionSearch`); answered with [`AcpEvent::SessionsSearched`].
    pub fn search_sessions(&self, query: &str, limit: usize) -> Result<()> {
        ensure!(!query.trim().is_empty(), "Type something to search for");
        let cwd = self.root.to_string_lossy().into_owned();
        let params = json!({"cwd": cwd, "query": query, "limit": limit});
        let kind = PendingKind::SearchSessions {
            query: query.to_owned(),
        };
        ensure!(
            self.shared
                .lock()
                .ok()
                .is_some_and(|mut shared| shared.send_request(
                    "_tinyeditor/session/search",
                    &params,
                    kind
                )),
            "ACP agent connection is closed"
        );
        Ok(())
    }

    /// Renames a chat (agents advertising `tinyeditor/sessionRename`); `session/list` then
    /// shows the title. Answered with [`AcpEvent::SessionRenamed`].
    pub fn rename_session(&self, session: &str, title: &str) -> Result<()> {
        ensure!(!title.trim().is_empty(), "Type a title");
        let cwd = self.root.to_string_lossy().into_owned();
        let params = json!({"sessionId": session, "cwd": cwd, "title": title});
        let kind = PendingKind::RenameSession {
            session_id: session.to_owned(),
        };
        ensure!(
            self.shared
                .lock()
                .ok()
                .is_some_and(|mut shared| shared.send_request(
                    "_tinyeditor/session/rename",
                    &params,
                    kind
                )),
            "ACP agent connection is closed"
        );
        Ok(())
    }
}

pub(super) fn searched(query: String, result: Result<&Value, String>) -> AcpEvent {
    let parsed = result.map(|value| {
        let hits = value["results"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|hit| {
                Some(SessionHit {
                    session_id: hit["sessionId"].as_str()?.to_owned(),
                    title: hit["title"].as_str().unwrap_or_default().to_owned(),
                    snippet: hit["snippet"].as_str().unwrap_or_default().to_owned(),
                    matches: hit["matches"].as_u64().unwrap_or(0),
                })
            })
            .collect();
        (hits, value["unsearched"].as_u64().unwrap_or(0))
    });
    let unsearched = parsed.as_ref().map_or(0, |(_, n)| *n);
    AcpEvent::SessionsSearched {
        query,
        results: parsed.map(|(hits, _)| hits),
        unsearched,
    }
}

pub(super) fn renamed(session_id: String, result: Result<&Value, String>) -> AcpEvent {
    AcpEvent::SessionRenamed {
        session_id,
        result: result.and_then(|value| {
            value["title"]
                .as_str()
                .map(str::to_owned)
                .ok_or_else(|| "The agent returned no title".to_owned())
        }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn search_and_rename_answers_become_events() {
        let answer = json!({"query":"ledger","unsearched":2,"results":[
            {"sessionId":"s1","title":"Fix ledger","snippet":"…the ledger rounds…","matches":3},
            {"title":"no id"}
        ]});
        let AcpEvent::SessionsSearched {
            query,
            results,
            unsearched,
        } = searched("ledger".into(), Ok(&answer))
        else {
            panic!("search event");
        };
        assert_eq!((query.as_str(), unsearched), ("ledger", 2));
        let hits = results.unwrap();
        assert_eq!(hits.len(), 1, "a hit without an id is dropped");
        assert_eq!((hits[0].session_id.as_str(), hits[0].matches), ("s1", 3));
        let failed = searched("x".into(), Err("Type something".into()));
        assert!(matches!(
            failed,
            AcpEvent::SessionsSearched {
                results: Err(_),
                ..
            }
        ));
        let ok = renamed("s1".into(), Ok(&json!({"title":"New"})));
        assert_eq!(
            ok,
            AcpEvent::SessionRenamed {
                session_id: "s1".into(),
                result: Ok("New".into())
            }
        );
    }
}
