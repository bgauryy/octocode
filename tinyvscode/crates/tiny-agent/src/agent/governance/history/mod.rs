//! One private journal per chat, scoped by the caller to the workspace and account. Chats of
//! the same workspace in other scopes are listed too and copied here when opened (`scopes`).
use anyhow::{Context, Result, ensure};
use serde_json::{Value, json};
use std::fs::{self, File};
use std::io::{BufRead, BufReader, BufWriter, Read, Write};
use std::path::{Path, PathBuf};

use super::{MAX_CONTEXT_BYTES, Message};

mod archive;
mod listing;
mod recovery;
mod scopes;
mod search;
pub(in crate::agent) use search::{clean_title, title_receipt};

const LIST_PREFIX: &[u8] = b"{\"listing\":";

pub(in crate::agent) struct History(pub PathBuf, pub Option<&'static str>);

fn journal_limit() -> u64 {
    (MAX_CONTEXT_BYTES as u64 + super::MAX_RESPONSE_BYTES as u64) * 8
}

impl History {
    pub fn prepare(&self) -> Result<()> {
        let mut dir = fs::DirBuilder::new();
        dir.recursive(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::DirBuilderExt as _;
            dir.mode(0o700);
        }
        dir.create(&self.0)?;
        ensure!(
            fs::symlink_metadata(&self.0)?.is_dir(),
            "Invalid history directory"
        );
        Ok(())
    }

    fn path(&self, id: &str) -> Result<PathBuf> {
        ensure!(
            id.starts_with("direct-")
                && id.len() < 128
                && id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-'),
            "Invalid session ID"
        );
        Ok(self.0.join(format!("{id}.json")))
    }

    /// The chat's writer lock. A child process forked by another thread holds a copy of every
    /// open file description until it execs, so a lock released a moment ago can still read as
    /// held: a few short retries absorb that window, while a lock another client keeps still
    /// fails as busy.
    pub fn lock(&self, id: &str) -> Result<File> {
        const RETRIES: u32 = 20;
        let lock = archive::open_lock(&self.path(id)?.with_extension("lock"))?;
        let mut attempt = 0;
        loop {
            match lock.try_lock() {
                Ok(()) => return Ok(lock),
                Err(fs::TryLockError::WouldBlock) if attempt < RETRIES => {
                    attempt += 1;
                    std::thread::sleep(std::time::Duration::from_millis(5));
                }
                Err(error) => {
                    return Err(anyhow::Error::from(error))
                        .context("This chat is busy in another client");
                }
            }
        }
    }

    pub fn write(
        &self,
        id: &str,
        cwd: &str,
        rows: &[Message],
        pending: bool,
        model: &str,
    ) -> Result<()> {
        let mut temp = tempfile::Builder::new()
            .rand_bytes(24)
            .tempfile_in(&self.0)?;
        let mut listing =
            json!({"cwd":cwd, "model":model, "messages":rows.len(), "pending":pending});
        if let Some(wire) = self.1 {
            listing["wire"] = json!(wire);
        }
        if pending && rows.last().is_some_and(Message::is_user) {
            listing["generation"] = json!(
                temp.path()
                    .file_name()
                    .and_then(|name| name.to_str())
                    .context("Invalid generation")?
            );
        }
        // Put the bounded list projection first. Old readers ignore the extra field.
        let title = search::custom_title(rows)
            .or_else(|| {
                rows.iter().find_map(|message| match message {
                    Message::User(text) | Message::UserMedia { text, .. } => Some(text.as_str()),
                    _ => None,
                })
            })
            .unwrap_or("New chat")
            .chars()
            .take(80)
            .collect::<String>();
        let mut writer = BufWriter::new(temp.as_file_mut());
        writer.write_all(LIST_PREFIX)?;
        listing["title"] = json!(title);
        if let Some(plan) = super::plan::latest(rows)
            && let Some(entries) = plan["entries"].as_array()
            && !entries.is_empty()
        {
            let done = entries
                .iter()
                .filter(|e| e["status"] == "completed")
                .count();
            listing["planProgress"] = json!(format!("Plan {done}/{}", entries.len()));
        }
        serde_json::to_writer(&mut writer, &listing)?;
        write!(
            writer,
            ",\"version\":1,\"cwd\":{},\"pending\":{pending},\"messages\":",
            json!(cwd)
        )?;
        write_rows(&mut writer, rows)?;
        writer.write_all(b"}")?;
        writer.flush()?;
        drop(writer);
        ensure!(
            temp.as_file().metadata()?.len() <= journal_limit(),
            "Chat journal exceeds its limit"
        );
        temp.as_file().sync_all()?;
        let hot = self.path(id)?;
        temp.persist(&hot)?;
        // A committed plain journal wins following a crash between publication and cleanup.
        archive::retire_cold(&hot);
        recovery::retire(&hot);
        Ok(())
    }

    fn record(&self, id: &str) -> Result<Value> {
        let mut data = Vec::new();
        let limit = journal_limit();
        self.reader(id)?
            .0
            .take(limit + 1)
            .read_to_end(&mut data)
            .context("Could not decode chat journal")?;
        ensure!(data.len() as u64 <= limit, "Chat journal exceeds its limit");
        let value: Value = serde_json::from_slice(&data)?;
        ensure!(value["version"] == 1, "Unsupported chat journal");
        Ok(value)
    }

    pub fn load(&self, id: &str, cwd: &str) -> Result<(Vec<Message>, bool, Option<String>)> {
        let mut value = self.record(id)?;
        ensure!(
            value["cwd"].as_str() == Some(cwd),
            "Chat belongs to a different workspace"
        );
        self.merge_recovery(id, &mut value)?;
        let rows = value["messages"]
            .as_array()
            .context("Invalid chat journal")?
            .iter()
            .enumerate()
            .map(|(index, row)| {
                if row[0] == "exchange"
                    && let Some(checkpoint) = row.get(3)
                {
                    let covered = usize::try_from(
                        checkpoint["covered"]
                            .as_u64()
                            .context("Invalid checkpoint boundary")?,
                    )?;
                    ensure!(
                        covered > 0 && covered < index && value["messages"][covered][0] == "user",
                        "Invalid checkpoint boundary"
                    );
                    let summary = super::compact::params(checkpoint, None)?.to_owned();
                    let bytes = checkpoint
                        .get("bytes")
                        .filter(|v| !v.is_null())
                        .map(|v| serde_json::from_value::<(usize, usize)>(v.clone()))
                        .transpose()?;
                    ensure!(
                        bytes.is_none_or(|(before, after)| before > after),
                        "Invalid checkpoint receipt"
                    );
                    return Ok(Message::Checkpoint {
                        covered,
                        summary,
                        bytes,
                    });
                }
                if row[0] == "exchange" {
                    let mut rows = row[1].as_array().context("Invalid tool exchange")?.clone();
                    super::skill_receipt::restore(&mut rows);
                    return Ok(Message::ToolExchange {
                        rows,
                        display: row
                            .get(2)
                            .and_then(Value::as_array)
                            .map(|events| events.clone().into())
                            .unwrap_or_default(),
                    });
                }
                let text = row
                    .get(1)
                    .and_then(Value::as_str)
                    .context("Invalid chat message")?
                    .to_owned();
                match row.get(0).and_then(Value::as_str) {
                    Some("user") => {
                        if let Some(raw_parts) = row.get(2).filter(|v| v.is_array()) {
                            let parts: Vec<crate::direct::context::multimodal::MediaPart> =
                                serde_json::from_value(raw_parts.clone())
                                    .context("Invalid multimodal attachments in chat journal")?;
                            Ok(Message::UserMedia {
                                text,
                                parts: parts.into(),
                            })
                        } else {
                            Ok(Message::User(text))
                        }
                    }
                    Some("assistant") => Ok(Message::Assistant(text)),
                    _ => anyhow::bail!("Invalid journal role"),
                }
            })
            .collect::<Result<Vec<_>>>()?;
        Ok((
            rows,
            value["pending"] == true,
            value
                .pointer("/listing/model")
                .and_then(Value::as_str)
                .map(str::to_owned),
        ))
    }

    fn listing(&self, id: &str) -> Result<Value> {
        self.listing_from(id, self.reader(id)?.0)
    }
    fn listing_from(&self, id: &str, mut file: BufReader<Box<dyn Read>>) -> Result<Value> {
        if file.fill_buf()?.starts_with(LIST_PREFIX) {
            file.consume(LIST_PREFIX.len());
            // Limit untrusted data as in record(). For our journals this stops at the
            // closing brace of the summary and never decodes the conversation.
            return serde_json::Deserializer::from_reader(file.take(MAX_CONTEXT_BYTES as u64))
                .into_iter::<Value>()
                .next()
                .context("Missing chat summary")?
                .context("Invalid chat summary");
        }
        let record = self.record(id)?;
        let title = record
            .pointer("/messages/0/1")
            .and_then(Value::as_str)
            .unwrap_or("New chat")
            .chars()
            .take(80)
            .collect::<String>();
        Ok(json!({"cwd":record["cwd"],"title":title}))
    }

    /// Check concurrent changes under the writer lock using the compact listing when available.
    pub fn unchanged(
        &self,
        id: &str,
        cwd: &str,
        count: usize,
        model: &str,
        default_model: &str,
    ) -> Result<bool> {
        let listing = self.listing(id)?;
        ensure!(
            listing["cwd"] == cwd,
            "Chat belongs to a different workspace"
        );
        let (stored_count, pending, stored_model) = if listing["messages"].is_u64() {
            (
                self.recovered_count(id, &listing)?,
                listing["pending"] == true,
                listing["model"]
                    .as_str()
                    .unwrap_or(default_model)
                    .to_owned(),
            )
        } else {
            let (rows, pending, model) = self.load(id, cwd)?;
            (
                rows.len(),
                pending,
                model.unwrap_or_else(|| default_model.to_owned()),
            )
        };
        ensure!(
            count == stored_count && model == stored_model,
            "Chat changed in another client. Reload before sending."
        );
        Ok(pending)
    }

    pub fn list(&self, cwd: &str) -> Result<Value> {
        let mut chats = std::collections::BTreeMap::new();
        let mut unreadable = 0_u64;
        for id in self.journal_ids()? {
            match self.cached_listing(&id) {
                Ok((listing, modified)) => match listing["cwd"].as_str() {
                    Some(root) if root != cwd => {}
                    Some(_) if listing["title"].is_string() => {
                        chats.insert(id, (listing, modified));
                    }
                    _ => unreadable += 1,
                },
                Err(_) => unreadable += 1,
            }
        }
        // The same chat may sit in several scopes once it moved; its newest copy is listed.
        for (id, (listing, modified)) in self.foreign_listings(cwd) {
            if chats.get(&id).is_none_or(|(_, own)| *own < modified) {
                chats.insert(id, (listing, modified));
            }
        }
        let mut rows: Vec<_> = chats
            .into_iter()
            .map(|(id, (listing, modified))| {
                let mut row = json!({"sessionId":id,"cwd":cwd,"title":listing["title"],"_meta":{"tinyeditor/planProgress":listing["planProgress"]}});
                if let Some(stamp) = modified
                    .duration_since(std::time::SystemTime::UNIX_EPOCH)
                    .ok()
                    .and_then(|d| crate::acp::updated_at(d.as_secs()))
                {
                    row["updatedAt"] = json!(stamp);
                }
                (modified, id, row)
            })
            .collect();
        rows.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| b.1.cmp(&a.1)));
        let mut result =
            json!({"sessions":rows.into_iter().map(|(_, _, row)|row).collect::<Vec<_>>()});
        if unreadable > 0 {
            result["_meta"]["tinyeditor/unreadableJournals"] = json!(unreadable);
        }
        Ok(result)
    }
}

fn write_rows(mut writer: impl Write, rows: &[Message]) -> Result<()> {
    writer.write_all(b"[")?;
    for (index, row) in rows.iter().enumerate() {
        if index != 0 {
            writer.write_all(b",")?;
        }
        match row {
            Message::Checkpoint {
                covered,
                summary,
                bytes,
            } => {
                // Old readers see an empty tool exchange and retain the complete original transcript.
                serde_json::to_writer(
                    &mut writer,
                    &json!(["exchange",[],[],{"covered":covered,"summary":summary,"bytes":bytes}]),
                )?;
            }
            Message::ToolExchange { rows, display } => {
                // Legacy readers decode only the first two tuple elements.
                serde_json::to_writer(&mut writer, &("exchange", rows, display.as_ref()))?;
            }
            Message::UserMedia { text, parts } => {
                serde_json::to_writer(&mut writer, &("user", text, parts.as_ref()))?;
            }
            row => serde_json::to_writer(&mut writer, &row.parts())?,
        }
    }
    writer.write_all(b"]")?;
    Ok(())
}

pub(in crate::agent) fn workspace(value: &Value) -> Result<String> {
    let cwd = Path::new(value["cwd"].as_str().context("Session cwd required")?).canonicalize()?;
    ensure!(
        cwd == std::env::current_dir()?.canonicalize()?,
        "Workspace does not match this connection"
    );
    Ok(cwd.to_string_lossy().into_owned())
}

#[cfg(test)]
mod tests;
