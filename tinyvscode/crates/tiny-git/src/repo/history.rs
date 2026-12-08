//! Commits: making one, reading the branch-graph history list, per-file timeline, and `git show`.

use std::path::Path;

use anyhow::Result;

use super::Repo;

/// One commit of the history list, including its `--graph` lane prefix and ref decorations.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Commit {
    pub hash: String,
    pub author: String,
    pub date: String,
    pub subject: String,
    /// Unicode branch-lane prefix for the commit line (e.g. `"● "`, `"│ ● "`).
    pub graph: String,
    /// Optional fork/merge connector line immediately following this commit (e.g. `"│╲"` or `"│╱"`).
    pub graph_connector: String,
    /// Comma-separated ref decorations from `%D` (e.g. `"HEAD -> main, tag: v0.1"`).
    pub refs: String,
}

fn prettify_graph(raw: &str) -> String {
    raw.chars()
        .map(|ch| match ch {
            '*' => '●',
            '|' => '│',
            '/' => '╱',
            '\\' => '╲',
            '_' | '-' => '─',
            other => other,
        })
        .collect()
}

fn parse_graph_log(raw: &str) -> Vec<Commit> {
    let mut commits: Vec<Commit> = Vec::new();
    for line in raw.lines() {
        if let Some((prefix, payload)) = line.split_once('\x1e') {
            let mut parts = payload.splitn(5, '\x1f');
            let Some(hash) = parts.next().filter(|s| !s.is_empty()) else {
                continue;
            };
            let author = parts.next().unwrap_or_default().to_owned();
            let date = parts.next().unwrap_or_default().to_owned();
            let refs = parts.next().unwrap_or_default().to_owned();
            let subject = parts.next().unwrap_or_default().to_owned();
            commits.push(Commit {
                hash: hash.to_owned(),
                author,
                date,
                subject,
                graph: prettify_graph(prefix),
                graph_connector: String::new(),
                refs,
            });
        } else if let Some(last) = commits.last_mut() {
            let clean = prettify_graph(line.trim_end());
            if !clean.trim().is_empty() && last.graph_connector.is_empty() {
                last.graph_connector = clean;
            }
        }
    }
    commits
}

impl Repo {
    /// Commits the index. `amend` rewrites the last commit instead of adding one.
    pub fn commit(&self, message: &str, amend: bool) -> Result<()> {
        self.trusted_only("Commit")?;
        let mut args = vec!["commit", "-q", "-F", "-"];
        if amend {
            args.push("--amend");
        }
        self.run_with_stdin(&args, message.as_bytes())
    }

    /// Subject and body of the last commit, for filling the box when amending.
    pub fn last_commit_message(&self) -> Result<String> {
        let out = self.run(["log", "-1", "--format=%B"])?;
        Ok(String::from_utf8_lossy(&out).trim_end().to_owned())
    }

    /// The last `limit` commits reachable from `HEAD` (with `--graph` lanes and `%D` refs).
    pub fn log(&self, limit: usize) -> Result<Vec<Commit>> {
        if !self.has_head() {
            return Ok(Vec::new());
        }
        let out = self.run([
            "log".to_owned(),
            "--graph".to_owned(),
            format!("-{limit}"),
            "--format=%x1e%h%x1f%an%x1f%ad%x1f%D%x1f%s".to_owned(),
            "--date=short".to_owned(),
        ])?;
        Ok(parse_graph_log(&String::from_utf8_lossy(&out)))
    }

    /// Per-file commit history (`git log --follow -- <path>`) for the File Timeline view.
    pub fn file_log(&self, path: &Path, limit: usize) -> Result<Vec<Commit>> {
        if !self.has_head() {
            return Ok(Vec::new());
        }
        let rel = path.strip_prefix(self.root()).unwrap_or(path);
        let rel_str = rel.to_string_lossy().into_owned();
        if rel_str.is_empty() {
            return Ok(Vec::new());
        }
        let out = self.run([
            "--literal-pathspecs".to_owned(),
            "log".to_owned(),
            "--follow".to_owned(),
            format!("-{limit}"),
            "--format=%x1e%h%x1f%an%x1f%ad%x1f%D%x1f%s".to_owned(),
            "--date=short".to_owned(),
            "--".to_owned(),
            rel_str,
        ])?;
        Ok(parse_graph_log(&String::from_utf8_lossy(&out)))
    }

    /// Unified diff of a single file in `commit` (`git show --format= <commit> -- <path>`).
    pub fn show_file_diff(&self, commit: &str, path: &Path) -> Result<String> {
        let rel = path.strip_prefix(self.root()).unwrap_or(path);
        let rel_str = rel.to_string_lossy().into_owned();
        let out = self.run([
            "--literal-pathspecs",
            "show",
            "--format=",
            "--no-color",
            "--no-ext-diff",
            "--no-textconv",
            "--end-of-options",
            commit,
            "--",
            &rel_str,
        ])?;
        Ok(String::from_utf8_lossy(&out).into_owned())
    }

    /// What one commit changed, as the text of `git show`: per file a `diff --git` header
    /// and its hunks. The commit message is left out; the caller has it from [`Repo::log`].
    pub fn show(&self, commit: &str) -> Result<String> {
        // `--end-of-options` keeps a name that starts with a dash from being read as an option.
        let out = self.run([
            "show",
            "--format=",
            "--no-color",
            "--no-ext-diff",
            "--no-textconv",
            "--end-of-options",
            commit,
        ])?;
        Ok(String::from_utf8_lossy(&out).into_owned())
    }
}
