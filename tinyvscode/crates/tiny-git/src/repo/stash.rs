//! The stash: put every change aside, list the stashes, and pop one back.

use anyhow::Result;

use super::Repo;

impl Repo {
    /// Puts every change, untracked files included, on the stash and leaves a clean working
    /// tree. Refused while restricted: checking files out runs the folder's filters and hooks.
    pub fn stash(&self, message: &str) -> Result<()> {
        self.trusted_only("Stash")?;
        let mut args = vec!["stash", "push", "--include-untracked", "-q"];
        if !message.trim().is_empty() {
            args.extend(["-m", message]);
        }
        self.run(args).map(drop)
    }

    /// The stashes, newest first, as git names them (`stash@{0}: WIP on main: …`).
    pub fn stashes(&self) -> Result<Vec<String>> {
        let out = self.run(["stash", "list"])?;
        Ok(String::from_utf8_lossy(&out)
            .lines()
            .map(str::to_owned)
            .collect())
    }

    /// Applies the stash at `index` (0 is the newest) and drops it. When it does not apply
    /// cleanly git keeps the stash and its message is the error.
    pub fn pop_stash(&self, index: usize) -> Result<()> {
        self.trusted_only("Stash")?;
        self.run(["stash", "pop", "-q", &format!("stash@{{{index}}}")])
            .map(drop)
    }
}
