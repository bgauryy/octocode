//! `[cli_chat]`: what the agent CLIs on the CLI side of the agent panel may do, and what
//! they get, when tinyeditor runs them headless.
use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};

/// What a CLI may do in the workspace without stopping to ask, which in headless mode means
/// without being refused: a headless CLI has no one to ask.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum CliAccess {
    /// Whatever each CLI's own settings allow; tinyeditor adds no permission flags.
    Own,
    /// Edit files in the workspace and use tinyeditor's tools; shell commands follow the
    /// CLI's own settings.
    Edit,
    /// Edit files, run shell commands and use every tool and MCP server without asking.
    #[default]
    Full,
}

impl CliAccess {
    pub const ALL: [Self; 3] = [Self::Full, Self::Edit, Self::Own];

    pub fn label(self) -> &'static str {
        match self {
            Self::Full => "Full access",
            Self::Edit => "Edit files",
            Self::Own => "Each CLI's own settings",
        }
    }

    pub fn about(self) -> &'static str {
        match self {
            Self::Full => "Edit files, run commands (Bash) and use every tool without asking.",
            Self::Edit => "Edit files and use tinyeditor's tools; commands follow each CLI.",
            Self::Own => "tinyeditor adds no permission flags; each CLI's settings decide.",
        }
    }
}

/// Which of its own credentials a CLI runs on.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum CliAuth {
    /// The CLI's own sign-in (a Claude, `ChatGPT`, Cursor or Google plan): tinyeditor passes it
    /// no API key, so a key set for other tools cannot move its billing.
    #[default]
    Subscription,
    /// The vendor API key from the environment, billed per token.
    ApiKey,
}

impl CliAuth {
    pub const ALL: [Self; 2] = [Self::Subscription, Self::ApiKey];

    pub fn label(self) -> &'static str {
        match self {
            Self::Subscription => "Subscription sign-in",
            Self::ApiKey => "API key",
        }
    }

    pub fn key(self) -> &'static str {
        match self {
            Self::Subscription => "subscription",
            Self::ApiKey => "api-key",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(default)]
pub struct CliChatConfig {
    pub access: CliAccess,
    /// Pass the enabled servers of `[mcp.servers]` to every CLI session, beside the editor's.
    pub mcp_servers: bool,
    /// Extra arguments for one CLI, by executable: `claude = ["--model", "opus"]`. They go
    /// before tinyeditor's own, so the prompt stays the last argument.
    pub args: BTreeMap<String, Vec<String>>,
    /// Which credential each CLI runs on, by executable; a CLI not listed uses its sign-in.
    pub auth: BTreeMap<String, CliAuth>,
    /// The keychain reference of each CLI's stored API key, by executable; the key itself is
    /// only in the OS credential store (`PersonalSettings::set_cli_key`).
    pub keys: BTreeMap<String, String>,
    /// CLIs left out of the agent panel and the top bar although installed, by executable.
    pub disabled: BTreeSet<String>,
}

impl Default for CliChatConfig {
    fn default() -> Self {
        Self {
            access: CliAccess::Full,
            mcp_servers: true,
            args: BTreeMap::new(),
            auth: BTreeMap::new(),
            keys: BTreeMap::new(),
            disabled: BTreeSet::new(),
        }
    }
}

impl CliAccess {
    /// The value `config.toml` keeps for this access.
    pub fn key(self) -> &'static str {
        match self {
            Self::Full => "full",
            Self::Edit => "edit",
            Self::Own => "own",
        }
    }
}

impl super::PersonalSettings {
    /// Writes `[cli_chat]` as `cli` holds it.
    pub fn set_cli_chat(&mut self, cli: &CliChatConfig) -> anyhow::Result<()> {
        self.edit(|doc| write(doc, cli))
    }
}

/// `[cli_chat]`: `access`, `mcp_servers`, `disabled`, and one table each for `auth`, `keys`
/// and `args` (an array per executable). An empty map or set removes its entry.
pub(super) fn write(doc: &mut toml_edit::DocumentMut, cli: &CliChatConfig) -> anyhow::Result<()> {
    let table = super::settings::ensure_table(doc.as_table_mut(), "cli_chat")?;
    table.insert("access", toml_edit::value(cli.access.key()));
    table.insert("mcp_servers", toml_edit::value(cli.mcp_servers));
    if cli.disabled.is_empty() {
        table.remove("disabled");
    } else {
        let names: toml_edit::Array = cli.disabled.iter().map(String::as_str).collect();
        table.insert("disabled", toml_edit::value(names));
    }
    let auth = cli
        .auth
        .iter()
        .map(|(exe, choice)| (exe, toml_edit::value(choice.key())));
    write_map(table, "auth", auth)?;
    let keys = cli
        .keys
        .iter()
        .map(|(exe, reference)| (exe, toml_edit::value(reference)));
    write_map(table, "keys", keys)?;
    let args = cli.args.iter().map(|(exe, words)| {
        let array: toml_edit::Array = words.iter().map(String::as_str).collect();
        (exe, toml_edit::value(array))
    });
    write_map(table, "args", args)
}

/// Replaces the `name` table of `table` with `entries`, or removes it when there are none.
fn write_map<'a>(
    table: &mut dyn toml_edit::TableLike,
    name: &str,
    entries: impl Iterator<Item = (&'a String, toml_edit::Item)>,
) -> anyhow::Result<()> {
    let mut entries = entries.peekable();
    if entries.peek().is_none() {
        table.remove(name);
        return Ok(());
    }
    let map = super::settings::ensure_table(table, name)?;
    map.clear();
    for (key, value) in entries {
        map.insert(key, value);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::{CliAccess, CliChatConfig};
    use crate::PersonalSettings;

    /// Each `[cli_chat]` value written is the one read back, and clearing the arguments
    /// removes their table.
    #[test]
    fn cli_chat_settings_round_trip_through_the_settings_file() {
        let home = tempfile::tempdir().unwrap();
        let mut settings = PersonalSettings::load(home.path()).unwrap();
        assert_eq!(settings.config.cli_chat, CliChatConfig::default());
        let mut cli = CliChatConfig {
            access: CliAccess::Edit,
            mcp_servers: false,
            ..CliChatConfig::default()
        };
        cli.args
            .insert("claude".into(), vec!["--model".into(), "opus".into()]);
        cli.auth.insert("codex".into(), super::CliAuth::ApiKey);
        cli.disabled.insert("cursor-agent".into());
        settings.set_cli_chat(&cli).unwrap();
        assert_eq!(
            PersonalSettings::load(home.path()).unwrap().config.cli_chat,
            cli
        );
        cli.args.clear();
        settings.set_cli_chat(&cli).unwrap();
        let text = std::fs::read_to_string(home.path().join("config.toml")).unwrap();
        assert!(!text.contains("[cli_chat.args]"), "{text}");
        assert_eq!(
            PersonalSettings::load(home.path()).unwrap().config.cli_chat,
            cli
        );
    }
}
