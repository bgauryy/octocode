//! Direct headless vendor processes. No ACP connection or built-in agent loop.
mod access;
mod config;
mod output;
mod process;
mod reader;
mod status;
pub mod tally;
mod usage;
pub use process::{Run, start};
pub use status::{STATUS_TIMEOUT, SignInState, check_sign_in, sign_in_state};
use std::path::PathBuf;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Provider {
    Claude,
    Cursor,
    Antigravity,
    Codex,
    OpenCode,
}
impl Provider {
    pub const ALL: [Self; 5] = [
        Self::Claude,
        Self::Cursor,
        Self::Antigravity,
        Self::Codex,
        Self::OpenCode,
    ];
    pub fn name(self) -> &'static str {
        match self {
            Self::Claude => "Claude",
            Self::Cursor => "Cursor",
            Self::Antigravity => "Google Antigravity",
            Self::Codex => "Codex",
            Self::OpenCode => "OpenCode",
        }
    }
    pub fn executable(self) -> &'static str {
        match self {
            Self::Claude => "claude",
            Self::Cursor => "cursor-agent",
            Self::Antigravity => "agy",
            Self::Codex => "codex",
            Self::OpenCode => "opencode",
        }
    }
    pub fn args(self, prompt: &str, session: Option<&str>) -> Vec<String> {
        let mut args: Vec<String> = match self {
            Self::Claude => vec![
                "-p",
                "--verbose",
                "--include-partial-messages",
                "--output-format",
                "stream-json",
            ],
            Self::Antigravity => vec!["--output-format", "stream-json"],
            Self::Cursor => vec!["--print", "--output-format", "stream-json", "--trust"],
            Self::Codex => vec!["exec", "--json"],
            // `--standalone`: a private server, which reads this launch's config overlay
            // (`OPENCODE_CONFIG_CONTENT`) instead of an already running background service.
            Self::OpenCode => vec!["--format", "json", "--standalone"],
        }
        .into_iter()
        .map(str::to_owned)
        .collect();
        if let Some(id) = session {
            let resume = match self {
                Self::Codex => "resume",
                // `--resume` is an undocumented alias in agy; its documented flag is this one.
                Self::Antigravity => "--conversation",
                Self::OpenCode => "--session",
                _ => "--resume",
            };
            args.extend([resume.into(), id.into()]);
        }
        match self {
            Self::Antigravity => args.extend(["-p".into(), prompt.into()]),
            // The prompt goes on standard input ([`Self::prompt_on_stdin`]).
            Self::OpenCode => {}
            _ => args.extend(["--".into(), prompt.into()]),
        }
        args
    }

    /// The subcommand that must come before every other argument, since the access flags and
    /// the person's own arguments are options of it (`opencode run --auto -m …`).
    pub fn subcommand(self) -> &'static [&'static str] {
        match self {
            Self::OpenCode => &["run"],
            _ => &[],
        }
    }

    /// Whether the prompt is written to the CLI's standard input instead of its arguments:
    /// `OpenCode`'s `run` reads a missing message from stdin (anomalyco/opencode
    /// `packages/cli/src/run/run.ts`), so no prompt can be taken for a flag.
    /// The vendor's own sign-in command, after the executable. The CLI keeps what it gets
    /// in its own store; tinyeditor never reads it.
    pub fn sign_in(self) -> &'static [&'static str] {
        match self {
            Self::Claude | Self::OpenCode => &["auth", "login"],
            Self::Codex | Self::Cursor | Self::Antigravity => &["login"],
        }
    }

    /// The vendor's documented install command, checked 10 Dec 2026 against the page beside
    /// each; shown, never run. `None` keeps the page to naming the executable.
    pub fn install_hint(self) -> Option<&'static str> {
        match self {
            // https://code.claude.com/docs/en/setup
            Self::Claude => Some("npm install -g @anthropic-ai/claude-code"),
            // https://github.com/openai/codex (README)
            Self::Codex => Some("npm install -g @openai/codex"),
            // The opencode CLI's own install instructions (verified by the lead).
            Self::OpenCode => Some("npm i -g @opencode/cli"),
            // https://antigravity.google/docs (Get started); a macOS and Linux script.
            Self::Antigravity if !cfg!(windows) => {
                Some("curl -fsSL https://antigravity.google/cli/install.sh | bash")
            }
            // cursor.com/cli now redirects to another product's installer: no verified command.
            Self::Antigravity | Self::Cursor => None,
        }
    }

    /// The variable a key stored for this CLI is handed over in.
    pub fn key_variable(self) -> &'static str {
        match self {
            Self::Claude => "ANTHROPIC_API_KEY",
            Self::Codex => "CODEX_API_KEY",
            Self::Cursor => "CURSOR_API_KEY",
            Self::Antigravity => "GEMINI_API_KEY",
            Self::OpenCode => "OPENCODE_API_KEY",
        }
    }

    pub fn prompt_on_stdin(self) -> bool {
        self == Self::OpenCode
    }
}

pub struct Request {
    pub provider: Provider,
    pub program: PathBuf,
    pub root: PathBuf,
    pub prompt: String,
    pub session: Option<String>,
    pub extra_args: Vec<String>,
    pub env: Vec<(String, String)>,
    pub launcher: PathBuf,
    pub socket: Option<PathBuf>,
    pub home: PathBuf,
    pub servers: Vec<crate::acp::ExternalMcpServer>,
    /// What the CLI may do without asking; see [`Provider::access_args`].
    pub access: tiny_config::CliAccess,
    /// Which credential the CLI runs on; see `config::credentials`.
    pub auth: tiny_config::CliAuth,
    /// The keychain reference of the key stored for this CLI (`[cli_chat.keys]`), read at
    /// launch under API key mode before the environment is.
    pub key_ref: Option<String>,
}

/// Tokens as a CLI reports them. `input` counts the whole prompt, `cached` the part of it read
/// from the vendor's cache and `cache_write` the part written to it; `cost_usd` only where the
/// CLI states a cost.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Usage {
    pub input: u64,
    pub cached: Option<u64>,
    pub cache_write: Option<u64>,
    pub output: u64,
    pub cost_usd: Option<f64>,
}

/// Two reports added up (`OpenCode` reports each step).
impl std::ops::Add for Usage {
    type Output = Self;
    fn add(self, other: Self) -> Self {
        Self {
            input: self.input.saturating_add(other.input),
            cached: self
                .cached
                .zip(other.cached)
                .map(|(a, b)| a.saturating_add(b)),
            cache_write: self
                .cache_write
                .zip(other.cache_write)
                .map(|(a, b)| a.saturating_add(b)),
            output: self.output.saturating_add(other.output),
            cost_usd: match (self.cost_usd, other.cost_usd) {
                (None, None) => None,
                (a, b) => Some(a.unwrap_or(0.0) + b.unwrap_or(0.0)),
            },
        }
    }
}

/// What a usage report covers.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Scope {
    /// One model request: its prompt is what the context window holds now.
    Request,
    /// The whole turn.
    Turn,
    /// The whole conversation so far (Codex's `turn.completed`, Antigravity's `result`).
    Session,
}

/// One usage report: its tokens, what they cover, and for a request its model and the id
/// a CLI repeats when it reports the same request again.
#[derive(Debug, Clone, PartialEq)]
pub struct Report {
    pub usage: Usage,
    pub scope: Scope,
    pub model: Option<String>,
    pub id: Option<String>,
}

/// The credential a CLI reported using: a plan's sign-in or an API key.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Credential {
    SignIn,
    ApiKey,
}

#[derive(Debug)]
pub enum Event {
    Text(String),
    Session(String),
    Detail(String),
    /// A step the CLI started (a tool, a command, an edit), for the live status line.
    Activity(String),
    /// What a request, the turn or the conversation used, as the CLI reports it.
    Usage(Report),
    /// The context window of `model` the CLI states (Claude's `modelUsage.<model>.contextWindow`).
    Window {
        model: String,
        size: u64,
    },
    /// Which credential the CLI says it runs on (Claude's and Cursor's `apiKeySource`).
    Credential(Credential),
    Error(String),
    Finished {
        success: bool,
        cancelled: bool,
    },
}

#[cfg(test)]
mod auth_tests;
#[cfg(test)]
mod decode_tests;
#[cfg(test)]
mod status_tests;
#[cfg(test)]
mod tally_tests;
#[cfg(test)]
mod tests;
