//! Only writes after the current prompt belong in the replaceable recovery suffix.
use super::{History, Message, archive, journal_limit, write_rows};
use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::fs::{self, File};
use std::io::{BufRead, BufReader, BufWriter, ErrorKind, Read, Seek, Write};
use std::path::Path;

const PREFIX: &[u8] = b"{\"recovery\":";

#[derive(Debug, Serialize, Deserialize)]
struct Header {
    session: String,
    generation: String,
    base: usize,
    count: usize,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    plan_progress: Option<String>,
}

impl History {
    pub(in crate::agent) fn write_turn(
        &self,
        id: &str,
        cwd: &str,
        rows: &[Message],
        model: &str,
    ) -> Result<()> {
        let hot = self.path(id)?;
        let listing = self.listing(id)?;
        let Some(generation) = listing["generation"].as_str() else {
            return self.write(id, cwd, rows, true, model);
        };
        ensure!(
            listing["pending"] == true && listing["cwd"] == cwd && listing["model"] == model,
            "Mismatched pending turn"
        );
        let base = count(&listing)?;
        let suffix = rows.get(base..).context("Missing pending turn prefix")?;
        let header = Header {
            session: id.into(),
            generation: generation.into(),
            base,
            count: rows.len(),
            plan_progress: Some(crate::direct::plan::progress(rows).unwrap_or_default()),
        };
        let mut temp = tempfile::NamedTempFile::new_in(&self.0)?;
        {
            let mut writer = BufWriter::new(temp.as_file_mut());
            writer.write_all(PREFIX)?;
            serde_json::to_writer(&mut writer, &header)?;
            writer.write_all(b",\"messages\":")?;
            writer.flush()?;
        }
        let prefix_bytes = temp.as_file().metadata()?.len();
        {
            let mut writer = BufWriter::new(temp.as_file_mut());
            write_rows(&mut writer, suffix)?;
            writer.write_all(b"}")?;
            writer.flush()?;
        }
        // The base already has an array and its closing delimiters. Adding a nonempty
        // suffix adds its elements and one comma, without duplicating either envelope.
        let added =
            temp.as_file().metadata()?.len() - prefix_bytes - 3 + u64::from(!suffix.is_empty());
        ensure!(
            hot.metadata()?.len().saturating_add(added) <= journal_limit(),
            "Chat journal exceeds its limit"
        );
        temp.as_file().sync_all()?;
        temp.persist(hot.with_extension("recovery"))?;
        archive::sync_parent(&hot)?;
        Ok(())
    }

    pub(super) fn recovery_plan(&self, id: &str, listing: &Value) -> Result<Option<String>> {
        Ok(self
            .recovery(id, listing)?
            .and_then(|(header, _)| header.plan_progress))
    }

    fn recovery(&self, id: &str, listing: &Value) -> Result<Option<(Header, File)>> {
        let Some(generation) = listing["generation"]
            .as_str()
            .filter(|_| listing["pending"] == true)
        else {
            return Ok(None);
        };
        let file = match archive::regular(&self.path(id)?.with_extension("recovery"), false) {
            Ok(f) => f,
            Err(e) if e.kind() == ErrorKind::NotFound => return Ok(None),
            Err(e) => return Err(e.into()),
        };
        let mut reader = BufReader::new(&file);
        ensure!(
            reader.fill_buf()?.starts_with(PREFIX),
            "Invalid recovery record"
        );
        reader.consume(PREFIX.len());
        let header = serde_json::Deserializer::from_reader(reader.take(4096))
            .into_iter::<Header>()
            .next()
            .context("Missing recovery header")??;
        if header.session != id || header.generation != generation {
            return Ok(None);
        }
        ensure!(
            header.base == count(listing)? && header.count >= header.base,
            "Invalid recovery boundary"
        );
        Ok(Some((header, file)))
    }

    pub(super) fn recovered_count(&self, id: &str, listing: &Value) -> Result<usize> {
        Ok(self
            .recovery(id, listing)?
            .map_or(count(listing)?, |(header, _)| header.count))
    }

    pub(super) fn merge_recovery(&self, id: &str, record: &mut Value) -> Result<()> {
        let Some((header, mut file)) = self.recovery(id, &record["listing"])? else {
            return Ok(());
        };
        file.rewind()?;
        let envelope =
            PREFIX.len() + serde_json::to_vec(&header)?.len() + b",\"messages\":[]}".len();
        let base_bytes = self.path(id)?.metadata()?.len();
        let limit = journal_limit()
            .saturating_sub(base_bytes)
            .saturating_add(envelope as u64)
            .saturating_sub(u64::from(header.count > header.base));
        ensure!(
            file.metadata()?.len() <= limit,
            "Recovery exceeds journal limit"
        );
        let mut data = Vec::new();
        file.take(limit + 1).read_to_end(&mut data)?;
        ensure!(data.len() as u64 <= limit, "Recovery exceeds journal limit");
        let mut suffix: Value = serde_json::from_slice(&data)?;
        let rows = suffix["messages"]
            .as_array_mut()
            .context("Invalid recovery rows")?;
        let base = record["messages"]
            .as_array_mut()
            .context("Invalid journal rows")?;
        ensure!(
            base.len() == header.base && rows.len() == header.count - header.base,
            "Invalid recovery row count"
        );
        base.append(rows);
        Ok(())
    }
}

fn count(listing: &Value) -> Result<usize> {
    Ok(usize::try_from(
        listing["messages"]
            .as_u64()
            .context("Missing journal count")?,
    )?)
}

pub(super) fn retire(hot: &Path) {
    let suffix = hot.with_extension("recovery");
    if suffix.exists() && archive::sync_parent(hot).is_ok() {
        let _ = fs::remove_file(suffix);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recovery_is_scoped_to_one_session_and_pending_generation() {
        let scratch =
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../.octocode/tmp/tiny-direct-tests");
        fs::create_dir_all(&scratch).unwrap();
        let temp = tempfile::tempdir_in(scratch).unwrap();
        let journal = History(temp.path().into(), None);
        let id = "direct-one";
        let other = "direct-two";
        let mut rows = vec![Message::User("one".into())];
        journal.write(id, "ws", &rows, true, "m").unwrap();
        let hot = journal.path(id).unwrap();
        let saved_base = fs::read(&hot).unwrap();
        rows.push(Message::Assistant("confirmed".into()));
        journal.write_turn(id, "ws", &rows, "m").unwrap();
        let path = hot.with_extension("recovery");
        let stale = fs::read(&path).unwrap();
        assert_eq!(fs::read(&hot).unwrap(), saved_base);
        assert_eq!(journal.load(id, "ws").unwrap().0.len(), 2);
        assert!(journal.unchanged(id, "ws", 2, "m", "m").unwrap());
        journal.write(other, "ws", &rows[..1], true, "m").unwrap();
        fs::write(
            journal.path(other).unwrap().with_extension("recovery"),
            &stale,
        )
        .unwrap();
        assert_eq!(journal.load(other, "ws").unwrap().0.len(), 1);
        journal.write(id, "ws", &rows, false, "m").unwrap();
        assert!(!path.exists());
        fs::write(&path, &stale).unwrap();
        assert!(!journal.load(id, "ws").unwrap().1);
        assert_eq!(journal.load(id, "ws").unwrap().0.len(), 2);
        journal.write(id, "ws", &rows[..1], true, "m").unwrap();
        fs::write(&path, stale).unwrap();
        assert_eq!(journal.load(id, "ws").unwrap().0.len(), 1);
        fs::remove_file(&path).unwrap();
        fs::create_dir(&path).unwrap();
        assert!(journal.write_turn(id, "ws", &rows, "m").is_err());
    }
}
