//! Process-local paging for complete ACP transcript evidence.
use serde::Serialize;
use serde_json::{Value, json};
use tiny_agent::rpc;

#[derive(Serialize)]
pub(super) struct Message {
    pub(super) role: &'static str,
    pub(super) text: String,
}

pub(super) fn tool_receipt(update: &tiny_agent::acp::ToolUpdate) -> Option<String> {
    use tiny_agent::event::Outcome;
    let status = match &update.outcome {
        Outcome::Running => return None,
        Outcome::Unconfirmed => "Outcome unknown",
        Outcome::Ok(_) => "Completed",
        Outcome::Error(_) => "Failed",
    };
    let mut text = format!("{status} · {}", update.title);
    if let Some((path, _)) = update.locations.first() {
        text.push_str(" · ");
        text.push_str(path);
    }
    if let Outcome::Error(reason) = &update.outcome
        && !reason.is_empty()
    {
        text.push('\n');
        text.push_str(reason);
    }
    if let Some(output) = &update.output {
        text.push('\n');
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
            text: String::new(),
        }))
        / 6;
    let mut rows = Vec::new();
    let mut start = 0;
    while row.text.len() - start > max_text {
        let end = row.text.floor_char_boundary(start + max_text);
        rows.push(Message {
            role: row.role,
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
        let pages = build_pages(
            vec![
                Message {
                    role: "user",
                    text: "prompt".into(),
                },
                Message {
                    role: "assistant",
                    text: original.clone(),
                },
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
}
