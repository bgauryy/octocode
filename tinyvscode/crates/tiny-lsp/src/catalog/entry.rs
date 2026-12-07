//! A language and a server as the catalog describes them.

use std::path::{Path, PathBuf};

use serde::Deserialize;

use super::Recipe;

/// A language: the files that are written in it and the build files that name it.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Language {
    pub name: String,
    /// Lowercase, without the dot. The first one is the language's key for files matched by name.
    pub extensions: Vec<String>,
    /// Exact file names written in this language (`Dockerfile`).
    #[serde(default)]
    pub filenames: Vec<String>,
    /// Build manifests that name the language: exact names, or `*.suffix`.
    #[serde(default)]
    pub manifests: Vec<String>,
}

/// What a server needs to run, besides itself.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Runtime {
    None,
    Node,
    Python,
    Go,
    Java,
    Dotnet,
    Ruby,
    Php,
    Elixir,
    Swift,
    Dart,
    Haskell,
}

/// One language server.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ServerEntry {
    pub name: String,
    /// The file keys (extensions) it serves.
    pub languages: Vec<String>,
    /// The stdio launch line: the program, then its arguments, separated by spaces.
    pub command: String,
    pub runtime: Runtime,
    /// The keys this server is the first offer for.
    #[serde(default)]
    pub preferred: Vec<String>,
    /// `false`: never offered alone (it needs another server, or options this client does not
    /// send).
    #[serde(default = "yes")]
    pub standalone: bool,
    /// Programs it needs on `PATH` at run time (`go`, `java`).
    #[serde(default)]
    pub requires: Vec<String>,
    /// The folder under the servers directory, when several entries share one install.
    #[serde(default)]
    pub home: Option<String>,
    #[serde(default)]
    pub notes: String,
    /// Install recipes in the order they are offered, and toolchain detections.
    #[serde(default)]
    pub install: Vec<Recipe>,
}

fn yes() -> bool {
    true
}

impl ServerEntry {
    /// The program of the launch line.
    pub fn program(&self) -> &str {
        self.command.split_whitespace().next().unwrap_or_default()
    }

    /// The arguments of the launch line.
    pub fn args(&self) -> Vec<String> {
        self.command
            .split_whitespace()
            .skip(1)
            .map(str::to_owned)
            .collect()
    }

    /// This server's folder under the servers directory.
    pub fn home_in(&self, servers_dir: &Path) -> PathBuf {
        servers_dir.join(self.home.as_deref().unwrap_or(&self.name))
    }
}
