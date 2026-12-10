//! Process-local paging for complete ACP transcript evidence.
use serde::Serialize;
use serde_json::{Value, json};

use crate::rpc;

#[derive(Serialize)]
pub(super) struct Message {
    pub(super) role: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) usage: Option<Box<crate::usage::TurnUsage>>,
    pub(super) text: String,
}

pub(super) struct ToolRecord {
    update: crate::acp::ToolUpdate,
    receipt: Option<usize>,
}

impl super::Pending {
    pub(super) fn turn(&self) -> Option<&str> {
        match &self.command {
            super::Command::Prompt { session, .. } => Some(session),
            _ => None,
        }
    }

    pub(super) fn chunk(&mut self, session: &str, role: &'static str, text: String) {
        let wanted = self.turn() == Some(session)
            || matches!(&self.command, super::Command::Load(id) if id == session);
        if !wanted || self.cancelled {
            return;
        }
        if role == "user" && matches!(&self.command, super::Command::Load(_)) {
            self.close_tools();
        }
        if role == "assistant"
            && let Some(last) = self.transcript.last_mut()
            && last.role == "assistant"
            && last.usage.is_none()
        {
            last.text.push_str(&text);
            return;
        }
        self.transcript.push(Message {
            role,
            text,
            usage: None,
        });
    }

    pub(super) fn result(mut self, summary: Value, transcripts: &mut Transcripts) -> Value {
        self.close_tools();
        self.reply
            .send(transcripts.first(summary, self.transcript), false)
    }

    pub(super) fn close_tools(&mut self) {
        for record in std::mem::take(&mut self.updates).into_values() {
            if record.receipt.is_some() {
                continue;
            }
            let mut update = record.update;
            update.outcome = crate::event::Outcome::Unconfirmed;
            if let Some(text) = tool_receipt(&update) {
                self.transcript.push(Message {
                    role: "tool",
                    text,
                    usage: None,
                });
            }
        }
    }

    pub(super) fn plan(
        &mut self,
        sid: &str,
        entries: &[crate::acp::PlanEntry],
        outcome: crate::acp::PlanOutcome,
    ) {
        if self.cancelled
            || !(self.turn() == Some(sid)
                || matches!(&self.command, super::Command::Load(id) if id == sid))
        {
            return;
        }
        let position = self
            .transcript
            .iter()
            .rposition(|row| matches!(row.role, "plan" | "user"))
            .filter(|i| self.transcript[*i].role == "plan");
        if entries.is_empty() {
            if let Some(index) = position {
                self.transcript.remove(index);
                for receipt in self
                    .updates
                    .values_mut()
                    .filter_map(|record| record.receipt.as_mut())
                {
                    if *receipt > index {
                        *receipt -= 1;
                    }
                }
            }
            return;
        }
        let mut snapshot = json!({"entries": entries});
        if outcome != crate::acp::PlanOutcome::Active {
            snapshot["outcome"] = json!(outcome);
        }
        let text = snapshot.to_string();
        if let Some(index) = position {
            self.transcript[index].text = text;
        } else {
            self.chunk(sid, "plan", text);
        }
    }

    pub(super) fn tool(&mut self, sid: &str, mut update: crate::acp::ToolUpdate) {
        if self.cancelled
            || !(self.turn() == Some(sid)
                || matches!(&self.command, super::Command::Load(id) if id == sid))
        {
            return;
        }
        let mut receipt = None;
        if let Some(previous) = self.updates.remove(&update.id) {
            update.inherit(&previous.update);
            receipt = previous.receipt;
        }
        if let Some(text) = tool_receipt(&update) {
            if let Some(position) = receipt {
                self.transcript[position].text = text;
            } else {
                receipt = Some(self.transcript.len());
                self.chunk(sid, "tool", text);
            }
        }
        self.updates
            .insert(update.id.clone(), ToolRecord { update, receipt });
    }
}

pub(super) fn tool_receipt(update: &crate::acp::ToolUpdate) -> Option<String> {
    use crate::event::Outcome;
    let status = match &update.outcome {
        Outcome::Running => return None,
        Outcome::Unconfirmed => "Outcome unknown",
        Outcome::Ok(_) => "Completed",
        Outcome::Error(reason) if reason == "The user denied this tool call" => "Denied",
        Outcome::Error(_) => "Failed",
    };
    let mut text = format!("{status} · {}", update.title);
    if let Some((path, _)) = update.locations.first() {
        text.push_str(" · ");
        text.push_str(path);
    }
    if let Some(request) = &update.request {
        text.push_str("\nRequest\n");
        text.push_str(request);
    }
    if let Outcome::Error(reason) = &update.outcome
        && !reason.is_empty()
    {
        text.push('\n');
        text.push_str(reason);
    }
    if let Some(output) = &update.output {
        text.push_str("\nOutput\n");
        text.push_str(output);
    }
    Some(text)
}

/// The wire mirrors structured data in a JSON text block. Reserve space for its escaping,
/// the result envelope and the continuation, while preserving every original text byte.
const PAGE_BYTES: usize = rpc::MAX_LINE_BYTES / 4;

#[derive(Default)]
pub(super) struct Transcripts {
    next: u64,
    retained: Option<Transcript>,
}

struct Transcript {
    summary: Value,
    pages: Vec<Vec<Message>>,
}

impl Transcripts {
    pub(super) fn first(&mut self, summary: Value, rows: Vec<Message>) -> Value {
        let transcript = Transcript {
            summary,
            pages: build_pages(rows, PAGE_BYTES),
        };
        self.retained = None;
        if transcript.pages.len() == 1 {
            return transcript.page(0, 0);
        }
        self.next += 1;
        self.retained.insert(transcript).page(self.next, 0)
    }

    pub(super) fn page(&self, cursor: &str) -> Option<Value> {
        let (snapshot, page) = cursor.split_once(':')?;
        let snapshot = snapshot.parse::<u64>().ok()?;
        let page = page.parse().ok()?;
        let transcript = self.retained.as_ref().filter(|_| snapshot == self.next)?;
        transcript.pages.get(page)?;
        Some(transcript.page(snapshot, page))
    }
}

impl Transcript {
    fn page(&self, snapshot: u64, page: usize) -> Value {
        let mut response = self.summary.clone();
        response["transcript"] = json!(self.pages[page]);
        if page + 1 < self.pages.len() {
            response["responsePagination"] = json!({
                "next":{
                    "name":"agent_transcript_page",
                    "arguments":{"cursor":format!("{snapshot}:{}", page + 1)}
                }
            });
        }
        response
    }
}

fn build_pages(rows: Vec<Message>, budget: usize) -> Vec<Vec<Message>> {
    let mut pages = Vec::new();
    let mut page = Vec::new();
    let mut bytes = 0;
    for row in rows.into_iter().flat_map(|row| split_row(row, budget)) {
        let size = encoded_len(&row);
        if bytes + size > budget {
            pages.push(std::mem::take(&mut page));
            bytes = 0;
        }
        bytes += size;
        page.push(row);
    }
    pages.push(page);
    pages
}

fn split_row(mut row: Message, budget: usize) -> Vec<Message> {
    if encoded_len(&row) <= budget {
        return vec![row];
    }
    // A Unicode scalar occupies at most four UTF-8 bytes. JSON escapes at most six
    // output bytes per input byte. At the wire budget this leaves room for the role.
    let max_text = (budget
        - encoded_len(&Message {
            role: row.role,
            usage: None,
            text: String::new(),
        }))
        / 6;
    let mut rows = Vec::new();
    let mut start = 0;
    while row.text.len() - start > max_text {
        let end = row.text.floor_char_boundary(start + max_text);
        rows.push(Message {
            role: row.role,
            usage: None,
            text: row.text[start..end].to_owned(),
        });
        start = end;
    }
    row.text.drain(..start);
    rows.push(row);
    rows
}

fn encoded_len(row: &Message) -> usize {
    serde_json::to_vec(row)
        .expect("serialize transcript text")
        .len()
        + 1
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn continuations_reconstruct_all_unicode_rows_and_can_be_read_again() {
        let original = "a🔍\t繁体字\u{0000}b".repeat(100);
        let row = |role: &'static str, text: String| Message {
            role,
            usage: None,
            text,
        };
        let pages = build_pages(
            vec![
                row("user", "prompt".into()),
                row("assistant", original.clone()),
            ],
            160,
        );
        assert!(pages.len() > 2);
        assert!(
            pages
                .iter()
                .all(|rows| rows.iter().map(encoded_len).sum::<usize>() <= 160)
        );
        let transcript = Transcript {
            summary: json!({"sessionId":"test"}),
            pages,
        };
        let mut cached = Transcripts {
            next: 4,
            retained: Some(transcript),
        };
        let mut page = cached.page("4:0").expect("first");
        let mut rebuilt = String::new();
        loop {
            for row in page["transcript"].as_array().expect("rows") {
                if row["role"] == "assistant" {
                    rebuilt.push_str(row["text"].as_str().expect("text"));
                }
            }
            let Some(next) = page["responsePagination"]["next"]["arguments"]["cursor"].as_str()
            else {
                break;
            };
            assert_eq!(
                page["responsePagination"]["next"]["name"],
                "agent_transcript_page"
            );
            page = cached.page(next).expect("valid continuation");
        }
        assert_eq!(rebuilt, original);
        assert!(cached.page("4:0").is_some());
        assert!(cached.page("5:0").is_none());
        cached.first(json!({"sessionId":"next"}), Vec::new());
        assert!(cached.page("4:0").is_none());
    }

    #[test]
    fn late_tool_detail_updates_the_existing_transcript_receipt() {
        use super::super::{Command, Pending, Reply};
        use crate::acp::ToolUpdate;
        use crate::event::Outcome;
        let sid = "replayed";
        let mut pending = Pending {
            reply: Reply {
                id: json!(1),
                modern: false,
            },
            command: Command::Load(sid.into()),
            transcript: Vec::new(),
            updates: std::collections::BTreeMap::new(),
            cancelled: false,
            permissions: Vec::new(),
            session_ready: false,
        };
        let update = |title: &str, outcome, output: Option<&str>| ToolUpdate {
            metadata: Default::default(),
            id: "test-tool".into(),
            title: title.into(),
            outcome,
            locations: Vec::new(),
            has_diff: false,
            request: None,
            output: output.map(Into::into),
        };
        pending.chunk(sid, "user", "Earlier question".into());
        let step = crate::acp::PlanEntry {
            id: None,
            content: "Read".into(),
            priority: crate::acp::PlanPriority::Medium,
            status: crate::acp::PlanStatus::InProgress,
        };
        pending.plan(sid, &[step], crate::acp::PlanOutcome::Active);
        pending.tool(sid, update("Read", Outcome::Running, None));
        pending.tool(sid, update("", Outcome::Ok(String::new()), None));
        pending.chunk(sid, "assistant", "Read reply".into());
        pending.plan(sid, &[], crate::acp::PlanOutcome::Active);
        pending.tool(sid, update("", Outcome::Running, Some("late result")));
        pending.chunk(sid, "user", "Latest question".into());
        pending.tool(sid, update("Check", Outcome::Running, None));
        pending.close_tools();
        let rows = pending
            .transcript
            .iter()
            .map(|row| (row.role, row.text.as_str()))
            .collect::<Vec<_>>();
        assert_eq!(
            rows,
            [
                ("user", "Earlier question"),
                ("tool", "Completed · Read\nOutput\nlate result"),
                ("assistant", "Read reply"),
                ("user", "Latest question"),
                ("tool", "Outcome unknown · Check"),
            ]
        );
    }
}
