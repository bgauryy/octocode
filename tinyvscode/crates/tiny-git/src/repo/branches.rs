//! Branches and the network operations of the status bar.

use anyhow::Result;

use super::Repo;
use super::process::{REMOTE_GIT_TIMEOUT, check, run_command_bounded};

/// A network operation of the status bar.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SyncVerb {
    Fetch,
    Pull,
    Push,
}

impl Repo {
    /// Local branch names, most recently committed first.
    pub fn branches(&self) -> Result<Vec<String>> {
        let out = self.run([
            "for-each-ref",
            "--sort=-committerdate",
            "--format=%(refname:short)",
            "refs/heads",
        ])?;
        Ok(String::from_utf8_lossy(&out)
            .lines()
            .map(str::to_owned)
            .collect())
    }

    pub fn checkout(&self, branch: &str) -> Result<()> {
        let trimmed = branch.trim();
        if trimmed.is_empty() || trimmed.starts_with('-') {
            anyhow::bail!("invalid branch name `{branch}`");
        }
        self.run(["checkout", "-q", "--end-of-options", trimmed, "--"])
            .map(drop)
    }

    pub fn create_branch(&self, name: &str) -> Result<()> {
        let trimmed = name.trim();
        if trimmed.is_empty() || trimmed.starts_with('-') {
            anyhow::bail!("invalid branch name `{name}`");
        }
        self.run(["checkout", "-q", "-b", trimmed]).map(drop)
    }

    /// `fetch`, `pull` or `push`; returns what git printed.
    pub fn sync(&self, verb: SyncVerb) -> Result<String> {
        self.trusted_only("Fetch, pull and push")?;
        let args: &[&str] = match verb {
            SyncVerb::Fetch => &["fetch", "--prune"],
            SyncVerb::Pull => &["pull", "--ff-only"],
            SyncVerb::Push => &["push"],
        };
        let mut cmd = self.command();
        cmd.args(args);
        let out = run_command_bounded(cmd, None, REMOTE_GIT_TIMEOUT)?;
        check(&out, &[0])?;
        let mut text = String::from_utf8_lossy(&out.stdout).into_owned();
        text.push_str(&String::from_utf8_lossy(&out.stderr));
        Ok(text.trim().to_owned())
    }
}

#[cfg(test)]
mod tests {
    use super::Repo;

    #[test]
    fn checkout_and_create_branch_reject_option_prefixed_or_blank_names() {
        let dir = tempfile::TempDir::new().unwrap();
        std::process::Command::new("git")
            .args(["init", "-q"])
            .current_dir(dir.path())
            .status()
            .unwrap();
        let repo = Repo::discover_as(dir.path(), true).unwrap();
        assert!(repo.checkout("-f").is_err());
        assert!(repo.checkout("   ").is_err());
        assert!(repo.create_branch("-f").is_err());
        assert!(repo.create_branch("").is_err());
    }
}
