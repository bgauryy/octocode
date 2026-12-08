//! Content-addressed blob storage in the repository object database (`hash-object` / `cat-file`).

use anyhow::{Context as _, Result, bail};

use super::Repo;
use super::process::{LOCAL_GIT_TIMEOUT, check, run_command_bounded};

fn validate_blob_oid(oid: &str) -> Result<()> {
    if oid.starts_with('-')
        || !(40..=64).contains(&oid.len())
        || !oid.bytes().all(|b| b.is_ascii_hexdigit())
    {
        bail!("invalid git blob oid `{oid}`: expected 40..=64 ASCII hex characters");
    }
    Ok(())
}

impl Repo {
    /// Stores `bytes` as a loose git blob (`git hash-object -w --stdin`) and returns its hex OID.
    pub fn write_blob(&self, bytes: &[u8]) -> Result<String> {
        let mut cmd = self.command();
        cmd.env("GIT_OPTIONAL_LOCKS", "0")
            .args(["hash-object", "-w", "--stdin"]);
        let out = run_command_bounded(cmd, Some(bytes), LOCAL_GIT_TIMEOUT)?;
        check(&out, &[0])?;
        let raw =
            String::from_utf8(out.stdout).context("git hash-object returned non-UTF-8 output")?;
        let oid = raw.trim().to_owned();
        validate_blob_oid(&oid)?;
        Ok(oid)
    }

    /// Reads raw bytes for blob `oid` (`git cat-file blob <oid>`).
    pub fn read_blob(&self, oid: &str) -> Result<Vec<u8>> {
        validate_blob_oid(oid)?;
        let mut cmd = self.command();
        cmd.env("GIT_OPTIONAL_LOCKS", "0")
            .args(["cat-file", "blob", oid]);
        let out = run_command_bounded(cmd, None, LOCAL_GIT_TIMEOUT)?;
        check(&out, &[0])?;
        Ok(out.stdout)
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;
    use std::process::Command;

    use super::*;

    fn scratch_repo() -> (tempfile::TempDir, Repo) {
        let base =
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../.octocode/tmp/tiny-git-tests");
        std::fs::create_dir_all(&base).expect("create .octocode/tmp/tiny-git-tests");
        let dir = tempfile::TempDir::new_in(base).expect("tempdir");
        let mut cmd = Command::new("git");
        cmd.arg("-C").arg(dir.path()).args(["init", "-q"]);
        let out = run_command_bounded(cmd, None, LOCAL_GIT_TIMEOUT).expect("git init");
        assert!(out.status.success());
        let repo = Repo::discover_as(dir.path(), true).expect("discover repo");
        (dir, repo)
    }

    #[test]
    fn write_and_read_blob_round_trip_600_kib_payload() {
        let (_dir, repo) = scratch_repo();
        let payload: Vec<u8> = (0..(600 * 1024))
            .map(|i| u8::try_from((i * 31 + 17) % 256).expect("byte"))
            .collect();

        let oid = repo.write_blob(&payload).expect("write 600 KiB blob");
        assert!((40..=64).contains(&oid.len()), "oid={oid}");
        assert!(oid.bytes().all(|b| b.is_ascii_hexdigit()), "oid={oid}");

        let oid_again = repo.write_blob(&payload).expect("idempotent write");
        assert_eq!(oid, oid_again);

        let restored = repo.read_blob(&oid).expect("read 600 KiB blob");
        assert_eq!(restored.len(), payload.len());
        assert_eq!(restored, payload);
    }

    #[test]
    fn write_and_read_empty_blob_and_reject_invalid_oids() {
        let (_dir, repo) = scratch_repo();
        let empty_oid = repo.write_blob(b"").expect("write empty blob");
        assert_eq!(repo.read_blob(&empty_oid).expect("read empty blob"), b"");

        for bad in [
            "",
            "-p",
            "--batch",
            "-aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa",
            "deadbeef",
            &"a".repeat(39),
            &"a".repeat(65),
            &format!("{}g", "a".repeat(39)),
        ] {
            let err = repo.read_blob(bad).unwrap_err().to_string();
            assert!(err.contains("invalid git blob oid"), "bad={bad} err={err}");
        }

        let missing = "0".repeat(40);
        assert!(repo.read_blob(&missing).is_err());
    }
}
