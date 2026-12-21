//! What to tell someone whose Octocode has no GitHub token: GitHub tools
//! still answer, anonymously, and the two ways to give them one. The MCP
//! server says it on stderr after it starts; `install` says it after writing
//! an entry, where the client is known.
use super::tool_package::ToolPackage;
use octocode_providers::github::{GITHUB_LOGIN_COMMAND, GITHUB_TOKEN_GUIDE};

/// The notice the MCP server writes to its log: it cannot know the client,
/// so the token line shows the common `env` shape.
pub(super) fn startup_notice() -> [String; 4] {
    notice(
        r#"  Or add a token to this server's entry in your client config (plain text):  "env": {"GITHUB_TOKEN": "<your token>"}"#.to_owned(),
        "your MCP client",
    )
}

/// The notice after installing for `ide`: the token line is a command that
/// writes the token in that client's own format (`env`, `environment`, TOML).
pub(super) fn install_notice(ide: &str) -> [String; 4] {
    notice(
        format!(
            "  Or store a token in this entry (plain text):  GITHUB_TOKEN=<your token> {} install --ide {ide} --pass-env --force",
            ToolPackage::Research.launch()
        ),
        ide,
    )
}

fn notice(token_line: String, restart: &str) -> [String; 4] {
    [
        "No GitHub token found: GitHub tools run anonymously, limited to 60 requests an hour and public repositories, without code search, job logs or security alerts.".to_owned(),
        format!("  Sign in once:    {GITHUB_LOGIN_COMMAND}"),
        token_line,
        format!("  Then restart {restart}. Guide: {GITHUB_TOKEN_GUIDE}"),
    ]
}

#[cfg(test)]
mod tests;
