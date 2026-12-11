//! Cold journals retain their exact original bytes, modification time and workspace identity.
use super::{History, journal_limit};
use anyhow::{Context, Result, ensure};
use flate2::{Compression, read::MultiGzDecoder, write::GzEncoder};
use std::{
    collections::BTreeSet,
    fs::{self, File},
    io::{self, BufReader, ErrorKind, Read},
    path::Path,
    time::{Duration, SystemTime},
};

const COLD_AGE: Duration = Duration::from_hours(7 * 24);

#[cfg(unix)]
pub(super) fn regular(path: &Path, lock: bool) -> io::Result<File> {
    use rustix::fs::{Mode, OFlags, open};
    let access = if lock {
        OFlags::CREATE | OFlags::RDWR
    } else {
        OFlags::RDONLY
    };
    let fd = open(
        path,
        access | OFlags::NOFOLLOW | OFlags::CLOEXEC | OFlags::NONBLOCK,
        Mode::RUSR | Mode::WUSR,
    )?;
    let file = File::from(fd);
    if !file.metadata()?.is_file() {
        return Err(io::Error::new(
            ErrorKind::InvalidData,
            "Expected a regular chat file",
        ));
    }
    Ok(file)
}

#[cfg(not(unix))]
pub(super) fn regular(path: &Path, lock: bool) -> io::Result<File> {
    if fs::symlink_metadata(path).is_ok_and(|m| !m.is_file()) {
        return Err(io::Error::new(
            ErrorKind::InvalidData,
            "Expected a regular chat file",
        ));
    }
    File::options()
        .read(true)
        .write(lock)
        .create(lock)
        .open(path)
}

pub(super) fn open_lock(path: &Path) -> Result<File> {
    Ok(regular(path, true)?)
}

pub(super) fn sync_parent(path: &Path) -> io::Result<()> {
    #[cfg(unix)]
    {
        File::open(
            path.parent()
                .ok_or_else(|| io::Error::other("Missing journal directory"))?,
        )?
        .sync_all()
    }
    #[cfg(not(unix))]
    {
        let _ = path;
        Ok(())
    }
}

pub(super) fn retire_cold(hot: &Path) {
    let cold = hot.with_extension("json.gz");
    if fs::symlink_metadata(&cold).is_ok_and(|m| m.is_file()) && sync_parent(hot).is_ok() {
        let _ = fs::remove_file(cold);
    }
}
impl History {
    pub(super) fn journal_ids(&self) -> Result<BTreeSet<String>> {
        let mut ids = BTreeSet::new();
        for entry in fs::read_dir(&self.0)? {
            let name = entry?.file_name();
            if let Some(id) = name.to_str().and_then(|s| {
                s.strip_suffix(".json")
                    .or_else(|| s.strip_suffix(".json.gz"))
            }) {
                ids.insert(id.to_owned());
            }
        }
        Ok(ids)
    }

    pub(super) fn reader(&self, id: &str) -> Result<(BufReader<Box<dyn Read>>, SystemTime)> {
        let hot = self.path(id)?;
        let (file, compressed) = match regular(&hot, false) {
            Ok(file) => (file, false),
            Err(err) if err.kind() == ErrorKind::NotFound => {
                match regular(&hot.with_extension("json.gz"), false) {
                    Ok(f) => (f, true),
                    // A concurrent restore atomically installed the plain file before unlinking gzip.
                    Err(err) if err.kind() == ErrorKind::NotFound => (regular(&hot, false)?, false),
                    Err(err) => return Err(err.into()),
                }
            }
            Err(err) => return Err(err.into()),
        };
        let meta = file.metadata()?;
        let reader: Box<dyn Read> = if compressed {
            // Bound compressed input as well as decompressed output in record()/listing_from().
            ensure!(
                meta.len() <= journal_limit() + journal_limit() / 8,
                "Compressed chat journal exceeds its limit"
            );
            Box::new(MultiGzDecoder::new(file))
        } else {
            Box::new(file)
        };
        Ok((BufReader::new(reader), meta.modified()?))
    }

    pub fn start_archiving(&self, cwd: &str) -> bool {
        let history = Self(self.0.clone(), self.1);
        let cwd = cwd.to_owned();
        std::thread::Builder::new()
            .name("direct-history-compression".into())
            .spawn(move || {
                if let Ok(ids) = history.journal_ids() {
                    let now = SystemTime::now();
                    for id in ids {
                        let _ = history.archive_if_cold(&id, &cwd, now);
                    }
                }
            })
            .is_ok()
    }

    fn archive_if_cold(&self, id: &str, cwd: &str, now: SystemTime) -> Result<()> {
        let hot = self.path(id)?;
        let old = |modified| {
            now.duration_since(modified)
                .is_ok_and(|age| age >= COLD_AGE)
        };
        if !fs::symlink_metadata(&hot).is_ok_and(|m| m.is_file() && m.modified().is_ok_and(old)) {
            return Ok(());
        }
        let _lock = self.lock(id)?;
        let input = regular(&hot, false)?;
        let meta = input.metadata()?;
        let modified = meta.modified()?;
        if !old(modified) {
            return Ok(());
        }
        ensure!(
            meta.len() <= journal_limit(),
            "Chat journal exceeds its limit"
        );
        // Fully validate the original. Pending turns must retain their interrupted-turn recovery.
        if self.load(id, cwd)?.1 {
            return Ok(());
        }
        // Reclaim an interrupted compression on the next pass under this session's writer lock.
        let staging = format!("{id}.gzip-stage");
        let _ = fs::remove_file(self.0.join(&staging));
        let mut tmp = tempfile::Builder::new()
            .prefix(&staging)
            .rand_bytes(0)
            .tempfile_in(&self.0)?;
        let mut gz = GzEncoder::new(tmp.as_file_mut(), Compression::fast());
        let count = io::copy(&mut input.take(journal_limit() + 1), &mut gz)?;
        ensure!(
            count == meta.len(),
            "Chat journal changed during compression"
        );
        gz.finish()?;
        if tmp.as_file().metadata()?.len() >= count {
            return Ok(());
        }
        tmp.as_file().set_modified(modified)?;
        tmp.as_file().sync_all()?;
        let cold = hot.with_extension("json.gz");
        tmp.persist(&cold)
            .context("Could not publish compressed chat journal")?;
        // Keep the original until the new name and payload have both reached disk.
        sync_parent(&cold)?;
        fs::remove_file(&hot)?;
        sync_parent(&hot)?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::direct::Message;
    use std::io::Write;

    fn scratch() -> tempfile::TempDir {
        let root =
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../.octocode/tmp/tiny-direct-tests");
        fs::create_dir_all(&root).unwrap();
        tempfile::tempdir_in(root).unwrap()
    }

    #[test]
    fn cold_roundtrip_preserves_bytes_order_permissions_and_the_active_writer() {
        let dir = scratch();
        let h = History(dir.path().into(), None);
        let mut archived = Vec::new();
        let now = SystemTime::now();
        for (id, age, pending, workspace) in [
            ("direct-old", COLD_AGE + Duration::from_secs(1), false, "ws"),
            ("direct-hot", Duration::ZERO, false, "ws"),
            ("direct-recover", COLD_AGE, true, "ws"),
            ("direct-foreign", COLD_AGE, false, "other"),
        ] {
            let text = format!("{id} {}", "body ".repeat(2000));
            h.write(
                id,
                workspace,
                &[Message::User(text.clone())],
                pending,
                "model",
            )
            .unwrap();
            let hot = h.path(id).unwrap();
            let original = fs::read(&hot).unwrap();
            File::options()
                .write(true)
                .open(&hot)
                .unwrap()
                .set_modified(now - age)
                .unwrap();
            let stamp = fs::metadata(&hot).unwrap().modified().unwrap();
            let lock = h.lock(id).unwrap();
            let _ = h.archive_if_cold(id, "ws", now);
            assert!(hot.is_file());
            drop(lock);
            if id == "direct-old" {
                fs::write(
                    dir.path().join("direct-old.gzip-stage"),
                    b"previous incomplete gzip",
                )
                .unwrap();
            }
            let result = h.archive_if_cold(id, "ws", now);
            let cold = hot.with_extension("json.gz");
            if id == "direct-old" {
                result.unwrap();
                assert!(!dir.path().join("direct-old.gzip-stage").exists());
                assert!(!hot.exists());
                archived = fs::read(&cold).unwrap();
                assert!(archived.len() < original.len());
                let mut decoded = Vec::new();
                MultiGzDecoder::new(archived.as_slice())
                    .read_to_end(&mut decoded)
                    .unwrap();
                assert_eq!(decoded, original);
                assert_eq!(fs::metadata(&cold).unwrap().modified().unwrap(), stamp);
                #[cfg(unix)]
                {
                    use std::os::unix::fs::PermissionsExt;
                    assert_eq!(
                        fs::metadata(cold).unwrap().permissions().mode() & 0o777,
                        0o600
                    );
                }
                let (rows, pending, model) = h.load(id, workspace).unwrap();
                assert_eq!(rows[0].parts().1, text.as_str());
                assert!(!pending);
                assert_eq!(model.as_deref(), Some("model"));
            } else {
                assert!(hot.is_file() && !cold.exists());
            }
        }
        // A crash with both representations must neither hide a newer hot write nor duplicate it.
        h.write(
            "direct-old",
            "ws",
            &[Message::User("newer".into())],
            false,
            "model",
        )
        .unwrap();
        let hot = h.path("direct-old").unwrap();
        let cold = hot.with_extension("json.gz");
        assert!(!cold.exists());
        fs::write(&cold, archived).unwrap();
        assert_eq!(
            h.list("ws").unwrap()["sessions"]
                .as_array()
                .unwrap()
                .iter()
                .filter(|row| row["sessionId"] == "direct-old")
                .count(),
            1
        );
        assert_eq!(h.load("direct-old", "ws").unwrap().0[0].parts().1, "newer");
    }

    #[test]
    fn small_legacy_journal_stays_plain_if_gzip_would_cost_more() {
        let dir = scratch();
        let h = History(dir.path().into(), None);
        let path = h.path("direct-small").unwrap();
        // Legacy records default missing pending to false.
        let raw = br#"{"version":1,"cwd":"w","messages":[]}"#;
        fs::write(&path, raw).unwrap();
        let now = SystemTime::now();
        File::options()
            .write(true)
            .open(&path)
            .unwrap()
            .set_modified(now - COLD_AGE)
            .unwrap();
        h.archive_if_cold("direct-small", "w", now).unwrap();
        assert_eq!(fs::read(&path).unwrap(), raw);
        assert!(!path.with_extension("json.gz").exists());
    }

    #[test]
    fn truncated_crc_and_oversized_gzip_fail_without_altering_either_file() {
        let dir = scratch();
        let h = History(dir.path().into(), None);
        let hot = h.path("direct-bad").unwrap();
        let cold = hot.with_extension("json.gz");
        let mut gzip = GzEncoder::new(Vec::new(), Compression::fast());
        gzip.write_all(br#"{"version":1,"cwd":"ws","pending":false,"messages":[]}"#)
            .unwrap();
        let bytes = gzip.finish().unwrap();
        fs::write(&cold, &bytes[..bytes.len() - 4]).unwrap();
        assert!(h.load("direct-bad", "ws").is_err());
        assert_eq!(
            h.list("ws").unwrap()["_meta"]["tinyeditor/unreadableJournals"],
            1
        );
        assert!(!hot.exists());
        assert_eq!(fs::read(&cold).unwrap(), &bytes[..bytes.len() - 4]);
        let mut gzip = GzEncoder::new(File::create(&cold).unwrap(), Compression::fast());
        io::copy(&mut io::repeat(b' ').take(journal_limit() + 50), &mut gzip).unwrap();
        gzip.finish().unwrap();
        assert!(
            h.load("direct-bad", "ws")
                .unwrap_err()
                .to_string()
                .contains("exceeds its limit")
        );
        assert!(!hot.exists() && cold.exists());
    }
}
