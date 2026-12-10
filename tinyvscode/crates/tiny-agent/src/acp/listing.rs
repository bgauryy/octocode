//! Follow session/list continuations within one workspace and publish a single coherent refresh.
use super::types::{AcpEvent, SessionSummary};
use super::worker::{PendingKind, Shared};
use anyhow::{Context, Result, bail, ensure};
use serde_json::{Value, json};
use std::{collections::HashSet, path::Path};

use time::{OffsetDateTime, format_description::well_known::Rfc3339};

pub(crate) fn updated_at(seconds: u64) -> Option<String> {
    OffsetDateTime::from_unix_timestamp(i64::try_from(seconds).ok()?)
        .ok()?
        .format(&Rfc3339)
        .ok()
}

fn unix_time(timestamp: &str) -> Option<u64> {
    OffsetDateTime::parse(timestamp, &Rfc3339)
        .ok()?
        .unix_timestamp()
        .try_into()
        .ok()
}

#[derive(Default)]
pub(super) struct Listing {
    cwd: String,
    rows: Vec<SessionSummary>,
    ids: HashSet<String>,
    cursors: HashSet<String>,
    unreadable: u64,
    refresh_requested: bool,
}

impl super::AcpClient {
    /// Requests the agent's saved sessions for this workspace (`session/list`).
    pub fn list_sessions(&self) -> Result<()> {
        let ok = self
            .shared
            .lock()
            .ok()
            .is_some_and(|mut g| g.start_listing(&self.root));
        if !ok {
            bail!("ACP agent connection is closed");
        }
        Ok(())
    }
}

impl Shared {
    pub(super) fn start_listing(&mut self, root: &Path) -> bool {
        if let Some(list) = &mut self.listing {
            list.refresh_requested = true;
            return true;
        }
        let cwd = root.to_string_lossy().into_owned();
        if !self.send_request(
            "session/list",
            &json!({"cwd":cwd}),
            PendingKind::SessionList,
        ) {
            return false;
        }
        self.listing = Some(Listing {
            cwd,
            ..Listing::default()
        });
        true
    }

    pub(super) fn list_page(&mut self, body: &Value) -> Option<AcpEvent> {
        let mut list = self.listing.take()?;
        if list.refresh_requested {
            // The server may already have snapshotted the page before a new chat was created.
            // Drop that snapshot and run one fresh scan for all intervening refresh requests.
            return (!self.start_listing(Path::new(&list.cwd))).then(|| {
                AcpEvent::SessionListError(
                    "The agent disconnected before refreshing chat history".into(),
                )
            });
        }
        if let Some(error) = body.get("error") {
            return Some(AcpEvent::SessionListError(
                error["message"]
                    .as_str()
                    .unwrap_or("The agent could not list this workspace's chats")
                    .into(),
            ));
        }
        match list.accept(&body["result"]) {
            Ok(Some(cursor)) => {
                if self.send_request(
                    "session/list",
                    &json!({"cwd":list.cwd,"cursor":cursor}),
                    PendingKind::SessionList,
                ) {
                    self.listing = Some(list);
                    None
                } else {
                    Some(AcpEvent::SessionListError(
                        "The agent disconnected while loading older chats".into(),
                    ))
                }
            }
            Ok(None) => Some(AcpEvent::SessionsListed {
                sessions: list.rows,
                unreadable: list.unreadable,
            }),
            Err(err) => Some(AcpEvent::SessionListError(err.to_string())),
        }
    }
}

impl Listing {
    fn accept(&mut self, result: &Value) -> Result<Option<String>> {
        let sessions = result["sessions"]
            .as_array()
            .context("Invalid session/list response: missing sessions")?;
        if let Some(unreadable) = result.pointer("/_meta/tinyeditor~1unreadableJournals") {
            self.unreadable = self.unreadable.saturating_add(
                unreadable
                    .as_u64()
                    .context("Invalid unreadable-journal count")?,
            );
        }
        for item in sessions {
            let Some(root) = item["cwd"]
                .as_str()
                .map(Path::new)
                .filter(|p| p.is_absolute())
            else {
                self.unreadable = self.unreadable.saturating_add(1);
                continue;
            };
            if root != Path::new(&self.cwd) {
                continue;
            }
            let Some(id) = item
                .get("sessionId")
                .or_else(|| item.get("id"))
                .and_then(Value::as_str)
                .filter(|s| !s.is_empty())
            else {
                self.unreadable = self.unreadable.saturating_add(1);
                continue;
            };
            if self.ids.insert(id.to_owned()) {
                self.rows.push(SessionSummary {
                    plan_progress: item["_meta"]["tinyeditor/planProgress"]
                        .as_str()
                        .filter(|s| !s.is_empty())
                        .map(str::to_owned),
                    id: id.into(),
                    title: item["title"]
                        .as_str()
                        .filter(|s| !s.is_empty())
                        .unwrap_or(id)
                        .into(),
                    updated_at: item["updatedAt"].as_str().map(str::to_owned),
                    updated_at_unix: item["updatedAt"].as_str().and_then(unix_time),
                });
            }
        }
        match &result["nextCursor"] {
            Value::Null => {
                self.rows
                    .sort_by_key(|row| std::cmp::Reverse(row.updated_at_unix));
                Ok(None)
            }
            Value::String(cursor) if !cursor.is_empty() => {
                ensure!(
                    self.cursors.insert(cursor.clone()),
                    "The agent repeated a session-list cursor; the list is incomplete"
                );
                Ok(Some(cursor.clone()))
            }
            _ => bail!("The agent returned an invalid session-list cursor"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn pages_sort_dated_sessions_and_keep_undated_vendor_order() {
        let mut listing = Listing {
            cwd: "/project".into(),
            ..Default::default()
        };
        let row =
            |id: &str, at: Option<&str>| json!({"cwd":"/project","sessionId":id,"updatedAt":at});
        listing.accept(&json!({"sessions":[row("untimed",None),row("old",Some("2025-12-01T00:00:00Z"))],"nextCursor":"a"})).unwrap();
        listing.accept(&json!({"sessions":[row("invalid",Some("12:00")),row("new",Some("2026-12-01T03:00:00+03:00"))]})).unwrap();
        assert_eq!(
            listing
                .rows
                .iter()
                .map(|r| r.id.as_str())
                .collect::<Vec<_>>(),
            ["new", "old", "untimed", "invalid"]
        );
    }

    #[test]
    fn rfc3339_age_handles_offsets_and_unknown_vendor_dates() {
        assert_eq!(updated_at(0).as_deref(), Some("1970-01-01T00:00:00Z"));
        assert_eq!(unix_time("1970-01-01T01:00:09.123+01:00"), Some(9));
        assert_eq!(unix_time("12:00"), None);
        assert_eq!(updated_at(u64::MAX), None);
    }
    #[test]
    fn a_cursor_cycle_and_an_invalid_page_never_replace_the_previous_snapshot() {
        let mut list = Listing::default();
        for cursor in ["first", "second"] {
            assert_eq!(
                list.accept(&json!({"sessions":[],"nextCursor":cursor}))
                    .unwrap()
                    .as_deref(),
                Some(cursor)
            );
        }
        assert!(
            list.accept(&json!({"sessions":[],"nextCursor":"first"}))
                .unwrap_err()
                .to_string()
                .contains("incomplete")
        );
        assert!(
            list.accept(&json!({"sessions":[],"nextCursor":false}))
                .is_err()
        );
        assert!(list.accept(&json!({})).is_err());
    }
    #[test]
    fn overlapping_refreshes_share_one_inflight_list_and_failed_refresh_can_retry() {
        let mut shared = Shared {
            stdin: None,
            next_id: 1,
            prompt_capabilities: super::super::negotiation::PromptCapabilities::default(),
            pending: std::collections::HashMap::new(),
            permissions: std::collections::HashMap::new(),
            next_perm: 0,
            stderr_tail: std::collections::VecDeque::new(),
            listing: Some(Listing::default()),
        };
        assert!(shared.start_listing(Path::new("/ws")));
        assert!(shared.pending.is_empty());
        assert!(matches!(
            shared.list_page(&json!({"error":{"message":"page unavailable"}})),
            Some(AcpEvent::SessionListError(_))
        ));
        assert!(shared.listing.is_none());
        assert!(!shared.start_listing(Path::new("/ws")));
    }
}
