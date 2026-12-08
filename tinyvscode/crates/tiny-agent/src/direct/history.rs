//! One private journal per chat, scoped by the caller to the profile and workspace.
use anyhow::{Context, Result, ensure};
use serde_json::{Value, json};
use std::fs::{self, File};
use std::io::{BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};

use super::{MAX_CONTEXT_BYTES, Message};

const LIST_PREFIX: &[u8] = b"{\"listing\":";

pub(super) struct History(pub PathBuf);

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

    pub fn lock(&self, id: &str) -> Result<File> {
        let mut options = File::options();
        options.read(true).write(true).create(true).truncate(false);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt as _;
            options.mode(0o600);
        }
        let lock = options.open(self.path(id)?.with_extension("lock"))?;
        lock.try_lock()
            .context("This chat is busy in another client")?;
        Ok(lock)
    }

    pub fn write(
        &self,
        id: &str,
        cwd: &str,
        rows: &[Message],
        pending: bool,
        model: &str,
    ) -> Result<()> {
        let mut temp = tempfile::NamedTempFile::new_in(&self.0)?;
        // Put the bounded list projection first. Old readers ignore the extra field.
        let title = rows
            .iter()
            .find_map(|message| match message {
                Message::User(text) => Some(text.as_str()),
                _ => None,
            })
            .unwrap_or("New chat")
            .chars()
            .take(80)
            .collect::<String>();
        temp.write_all(LIST_PREFIX)?;
        serde_json::to_writer(
            &mut temp,
            &json!({"cwd":cwd, "title":title, "model":model, "messages":rows.len(), "pending":pending}),
        )?;
        write!(
            temp,
            ",\"version\":1,\"cwd\":{},\"pending\":{pending},\"messages\":",
            json!(cwd)
        )?;
        temp.write_all(b"[")?;
        for (index, row) in rows.iter().enumerate() {
            if index != 0 {
                temp.write_all(b",")?;
            }
            match row {
                Message::Checkpoint { covered, summary } => {
                    // Old readers see an empty tool exchange and retain the complete original transcript.
                    serde_json::to_writer(
                        &mut temp,
                        &json!(["exchange",[],[],{"covered":covered,"summary":summary}]),
                    )?;
                }
                Message::ToolExchange { rows, display } => {
                    // Legacy readers decode only the first two tuple elements.
                    serde_json::to_writer(&mut temp, &("exchange", rows, display.as_ref()))?;
                }
                row => serde_json::to_writer(&mut temp, &row.parts())?,
            }
        }
        temp.write_all(b"]}")?;
        temp.flush()?;
        ensure!(
            temp.as_file().metadata()?.len() <= journal_limit(),
            "Chat journal exceeds its limit"
        );
        temp.as_file().sync_all()?;
        temp.persist(self.path(id)?)?;
        Ok(())
    }

    fn record(&self, id: &str) -> Result<Value> {
        let path = self.path(id)?;
        ensure!(
            fs::symlink_metadata(&path)?.is_file(),
            "Invalid chat journal"
        );
        let mut data = Vec::new();
        let limit = journal_limit();
        File::open(path)?.take(limit + 1).read_to_end(&mut data)?;
        ensure!(data.len() as u64 <= limit, "Chat journal exceeds its limit");
        let value: Value = serde_json::from_slice(&data)?;
        ensure!(value["version"] == 1, "Unsupported chat journal");
        Ok(value)
    }

    pub fn load(&self, id: &str, cwd: &str) -> Result<(Vec<Message>, bool, Option<String>)> {
        let value = self.record(id)?;
        ensure!(
            value["cwd"].as_str() == Some(cwd),
            "Chat belongs to a different workspace"
        );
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
                    return Ok(Message::Checkpoint { covered, summary });
                }
                if row[0] == "exchange" {
                    return Ok(Message::ToolExchange {
                        rows: row[1].as_array().context("Invalid tool exchange")?.clone(),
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
                    Some("user") => Ok(Message::User(text)),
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
        let path = self.path(id)?;
        ensure!(
            fs::symlink_metadata(&path)?.is_file(),
            "Invalid chat journal"
        );
        let mut file = BufReader::new(File::open(path)?);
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
        let (stored_count, pending, stored_model) =
            if let Some(messages) = listing["messages"].as_u64() {
                (
                    usize::try_from(messages)?,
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
        let mut rows = Vec::new();
        let mut unreadable = 0_u64;
        for item in fs::read_dir(&self.0)? {
            let path = item?.path();
            if path.extension().and_then(|s| s.to_str()) != Some("json") {
                continue;
            }
            let Some(id) = path.file_stem().and_then(|s| s.to_str()) else {
                continue;
            };
            let result = (|| -> Result<()> {
                let listing = self.listing(id)?;
                let root = listing["cwd"].as_str().context("Invalid chat workspace")?;
                if root == cwd {
                    let title = listing["title"].as_str().context("Invalid chat summary")?;
                    rows.push((
                        fs::symlink_metadata(&path)?.modified()?,
                        id.to_owned(),
                        json!({"sessionId":id,"cwd":cwd,"title":title}),
                    ));
                }
                Ok(())
            })();
            if result.is_err() {
                unreadable += 1;
            }
        }
        rows.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| b.1.cmp(&a.1)));
        let mut result =
            json!({"sessions":rows.into_iter().map(|(_, _, row)|row).collect::<Vec<_>>()});
        if unreadable > 0 {
            result["_meta"]["tinyeditor/unreadableJournals"] = json!(unreadable);
        }
        Ok(result)
    }
}

pub(super) fn workspace(value: &Value) -> Result<String> {
    let cwd = Path::new(value["cwd"].as_str().context("Session cwd required")?).canonicalize()?;
    ensure!(
        cwd == std::env::current_dir()?.canonicalize()?,
        "Workspace does not match this connection"
    );
    Ok(cwd.to_string_lossy().into_owned())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{Duration, SystemTime};

    #[test]
    fn list_supports_legacy_journals_and_reads_only_the_new_summary() {
        let dir = tempfile::tempdir().unwrap();
        let h = History(dir.path().into());
        fs::write(
            h.path("direct-old").unwrap(),
            r#"{"version":1,"cwd":"ws","messages":[["user","Old"]],"pending":false}"#,
        )
        .unwrap();
        h.write(
            "direct-new",
            "ws",
            &[Message::User("New".into())],
            false,
            "model",
        )
        .unwrap();
        assert!(
            !h.unchanged("direct-old", "ws", 1, "default", "default")
                .unwrap()
        );
        assert!(
            h.unchanged("direct-new", "ws", 1, "old-model", "model")
                .is_err()
        );
        assert!(
            h.unchanged("direct-new", "ws", 0, "model", "model")
                .is_err()
        );
        let path = h.path("direct-new").unwrap();
        let content = fs::read_to_string(&path).unwrap();
        fs::write(path, content.split_once(",\"version\":").unwrap().0).unwrap();
        assert_eq!(h.listing("direct-old").unwrap()["title"], "Old");
        assert_eq!(h.listing("direct-new").unwrap()["title"], "New");
        assert!(h.load("direct-new", "ws").is_err());
    }

    #[test]
    fn recently_active_chat_precedes_a_higher_process_id_after_restart() {
        let dir = tempfile::tempdir().unwrap();
        let history = History(dir.path().into());
        for (id, seconds) in [("direct-999", 10), ("direct-10", 30)] {
            history
                .write(id, "ws", &[Message::User(id.into())], false, "model")
                .unwrap();
            let file = File::options()
                .write(true)
                .open(history.path(id).unwrap())
                .unwrap();
            file.set_modified(SystemTime::UNIX_EPOCH + Duration::from_secs(seconds))
                .unwrap();
        }
        fs::write(history.path("direct-corrupt").unwrap(), b"{").unwrap();
        let result = history.list("ws").unwrap();
        assert_eq!(result["_meta"]["tinyeditor/unreadableJournals"], 1);
        let sessions = &result["sessions"];
        assert_eq!(sessions[0]["sessionId"], "direct-10");
        assert_eq!(sessions[1]["sessionId"], "direct-999");
    }
}
