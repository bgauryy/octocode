//! The permission flags each CLI takes for the access the person chose in `[cli_chat]`. A
//! headless CLI has no one to ask, so a tool it would ask about is refused: these flags say
//! up front what it may do.
use super::Provider;
use tiny_config::CliAccess;

impl Provider {
    /// Flags for `access`. `servers` are the MCP servers this launch adds (tinyeditor's own
    /// and the person's), which Edit access lets Claude call without asking.
    pub fn access_args(self, access: CliAccess, servers: &[String]) -> Vec<String> {
        let words: Vec<String> = match (self, access) {
            (_, CliAccess::Own) => return Vec::new(),
            (Self::Claude, CliAccess::Full) => {
                vec!["--permission-mode".into(), "bypassPermissions".into()]
            }
            (Self::Claude, CliAccess::Edit) => {
                let mut args = vec!["--permission-mode".into(), "acceptEdits".into()];
                if !servers.is_empty() {
                    args.push("--allowedTools".into());
                    args.extend(servers.iter().map(|name| format!("mcp__{name}")));
                }
                args
            }
            (Self::Codex, CliAccess::Full) => vec!["--sandbox".into(), "danger-full-access".into()],
            (Self::Codex, CliAccess::Edit) => vec!["--sandbox".into(), "workspace-write".into()],
            (Self::Cursor, CliAccess::Full) => vec!["--force".into(), "--approve-mcps".into()],
            (Self::Cursor, CliAccess::Edit) => vec!["--approve-mcps".into()],
            (Self::Antigravity, CliAccess::Full) => vec!["--dangerously-skip-permissions".into()],
            (Self::Antigravity, CliAccess::Edit) => vec!["--mode".into(), "accept-edits".into()],
            // Without `--auto` a headless OpenCode refuses every permission request; Edit's
            // narrower grant travels in the launch config ([`super::config`]).
            (Self::OpenCode, CliAccess::Full) => vec!["--auto".into()],
            (Self::OpenCode, CliAccess::Edit) => Vec::new(),
        };
        words
    }
}
