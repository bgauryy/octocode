//! One private journal per chat, scoped by the caller to the profile and workspace.
use anyhow::{Context, Result, ensure};
use serde_json::{Value, json};
use std::fs::{self, File};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};

use super::{MAX_CONTEXT_BYTES, Message};

pub(super) struct History(pub PathBuf);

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

    pub fn write(&self, id: &str, cwd: &str, rows: &[Message], pending: bool) -> Result<()> {
        let messages: Vec<_> = rows
            .iter()
            .map(|row| {
                let (role, text) = row.parts();
                json!([role, text])
            })
            .collect();
        let mut temp = tempfile::NamedTempFile::new_in(&self.0)?;
        serde_json::to_writer(
            &mut temp,
            &json!({"version":1,"cwd":cwd,"messages":messages,"pending":pending}),
        )?;
        temp.flush()?;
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
        let limit = (MAX_CONTEXT_BYTES as u64 + super::MAX_RESPONSE_BYTES as u64) * 8;
        File::open(path)?.take(limit + 1).read_to_end(&mut data)?;
        ensure!(data.len() as u64 <= limit, "Chat journal exceeds its limit");
        let value: Value = serde_json::from_slice(&data)?;
        ensure!(value["version"] == 1, "Unsupported chat journal");
        Ok(value)
    }

    pub fn load(&self, id: &str, cwd: &str) -> Result<(Vec<Message>, bool)> {
        let value = self.record(id)?;
        ensure!(
            value["cwd"].as_str() == Some(cwd),
            "Chat belongs to a different workspace"
        );
        let rows = value["messages"]
            .as_array()
            .context("Invalid chat journal")?
            .iter()
            .map(|row| {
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
        Ok((rows, value["pending"] == true))
    }

    pub fn list(&self, cwd: &str) -> Result<Vec<Value>> {
        let mut rows = Vec::new();
        for item in fs::read_dir(&self.0)? {
            let path = item?.path();
            if path.extension().and_then(|s| s.to_str()) != Some("json") {
                continue;
            }
            let Some(id) = path.file_stem().and_then(|s| s.to_str()) else {
                continue;
            };
            let meta = self.record(id)?;
            if meta["cwd"].as_str() == Some(cwd) {
                let title = meta
                    .pointer("/messages/0/1")
                    .and_then(Value::as_str)
                    .unwrap_or("New chat")
                    .chars()
                    .take(80)
                    .collect::<String>();
                let changed = fs::metadata(&path)?.modified()?;
                rows.push((
                    changed,
                    id.to_owned(),
                    json!({"sessionId":id,"cwd":cwd,"title":title}),
                ));
            }
        }
        rows.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| b.1.cmp(&a.1)));
        Ok(rows.into_iter().map(|(_, _, row)| row).collect())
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
    fn recently_active_chat_precedes_a_higher_process_id_after_restart() {
        let dir = tempfile::tempdir().unwrap();
        let history = History(dir.path().into());
        for (id, seconds) in [("direct-999", 10), ("direct-10", 30)] {
            history
                .write(id, "ws", &[Message::User(id.into())], false)
                .unwrap();
            let file = File::options()
                .write(true)
                .open(history.path(id).unwrap())
                .unwrap();
            file.set_modified(SystemTime::UNIX_EPOCH + Duration::from_secs(seconds))
                .unwrap();
        }
        let sessions = history.list("ws").unwrap();
        assert_eq!(sessions[0]["sessionId"], "direct-10");
        assert_eq!(sessions[1]["sessionId"], "direct-999");
    }
}
