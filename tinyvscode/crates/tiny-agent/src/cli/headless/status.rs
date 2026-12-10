//! Whether an installed CLI is signed in, and as which account, read from the vendor's own
//! status command. Only the state, an account label and a plan name are taken from what it
//! prints, which is never logged or kept; tinyeditor never reads a CLI's token store.
use super::Provider;
use serde_json::Value;
use std::io::Read;
use std::path::Path;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

/// How long a status command may take before its state is reported unknown. Each answers in
/// well under a second (measured 10 Dec 2026); a slower one is waiting on something.
pub const STATUS_TIMEOUT: Duration = Duration::from_secs(15);

/// The most of a status command's output read; the rest is left unread.
const OUTPUT_LIMIT: u64 = 64 * 1024;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SignInState {
    SignedIn {
        /// The account as the CLI names it (an email), when it does.
        account: Option<String>,
        /// The plan or login method, when the CLI states one.
        plan: Option<String>,
    },
    SignedOut,
    /// The state could not be read; the text says what to do instead.
    Unknown(String),
}

impl Provider {
    /// The vendor's status command, after the executable.
    pub fn status(self) -> &'static [&'static str] {
        match self {
            Self::Claude => &["auth", "status", "--json"],
            Self::Codex => &["login", "status"],
            Self::Cursor => &["status", "--format", "json"],
            Self::Antigravity => &["login", "--status"],
            // A private server, as a launch uses, instead of starting the background service.
            Self::OpenCode => &["auth", "list", "--format", "json", "--standalone"],
        }
    }

    /// The vendor's own sign-out command, after the executable.
    pub fn sign_out(self) -> &'static [&'static str] {
        match self {
            Self::Claude | Self::OpenCode => &["auth", "logout"],
            Self::Codex | Self::Cursor | Self::Antigravity => &["logout"],
        }
    }

    fn command_line(self, words: &[&str]) -> String {
        format!("{} {}", self.executable(), words.join(" "))
    }
}

/// The state shown when the status command gave nothing this parser knows.
fn unknown(provider: Provider) -> SignInState {
    SignInState::Unknown(hint(provider))
}

fn hint(provider: Provider) -> String {
    format!(
        "Sign in from a terminal: `{}`",
        provider.command_line(provider.sign_in())
    )
}

/// Reads `provider`'s status command output. Output it does not recognize (a CLI version
/// without that command, say) is [`SignInState::Unknown`], never a guess.
pub fn sign_in_state(
    provider: Provider,
    stdout: &str,
    stderr: &str,
    exit: Option<i32>,
) -> SignInState {
    let read = match provider {
        Provider::Claude => claude(stdout),
        Provider::Codex => codex(stdout, stderr),
        Provider::Cursor => cursor(stdout),
        Provider::Antigravity => antigravity(stdout, stderr, exit),
        Provider::OpenCode => opencode(stdout, exit),
    };
    read.unwrap_or_else(|| unknown(provider))
}

/// The one JSON value in `text`, between its first opening and last closing bracket, so a
/// warning line around it does not hide it.
fn json(text: &str, open: char, close: char) -> Option<Value> {
    let start = text.find(open)?;
    let end = text.rfind(close)?;
    serde_json::from_str(text.get(start..=end)?).ok()
}

fn text_field(value: &Value, key: &str) -> Option<String> {
    value
        .get(key)
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
}

/// `claude auth status --json`: `loggedIn`, `email`, `subscriptionType`, `authMethod`.
fn claude(stdout: &str) -> Option<SignInState> {
    let value = json(stdout, '{', '}')?;
    if !value.get("loggedIn")?.as_bool()? {
        return Some(SignInState::SignedOut);
    }
    let plan = text_field(&value, "subscriptionType").or_else(|| {
        text_field(&value, "authMethod").filter(|method| method != "claude.ai" && method != "none")
    });
    Some(SignInState::SignedIn {
        account: text_field(&value, "email").or_else(|| text_field(&value, "orgName")),
        plan,
    })
}

/// `codex login status`, on stderr: `Logged in using ChatGPT`, `Logged in using an API key -
/// <masked key>`, or `Not logged in`. The masked key is never taken.
fn codex(stdout: &str, stderr: &str) -> Option<SignInState> {
    for line in stderr.lines().chain(stdout.lines()).map(str::trim) {
        if line.starts_with("Not logged in") {
            return Some(SignInState::SignedOut);
        }
        if let Some(method) = line.strip_prefix("Logged in using ") {
            let plan = if method.starts_with("an API key") {
                "API key".to_owned()
            } else {
                method.trim().to_owned()
            };
            return Some(SignInState::SignedIn {
                account: None,
                plan: Some(plan).filter(|p| !p.is_empty()),
            });
        }
    }
    None
}

/// `cursor-agent status --format json`: `isAuthenticated` and, when Cursor could fetch it,
/// `userInfo.email`.
fn cursor(stdout: &str) -> Option<SignInState> {
    let value = json(stdout, '{', '}')?;
    if !value.get("isAuthenticated")?.as_bool()? {
        return Some(SignInState::SignedOut);
    }
    Some(SignInState::SignedIn {
        account: value
            .get("userInfo")
            .and_then(|info| text_field(info, "email")),
        plan: None,
    })
}

/// `agy login --status`: exit 0 with `Signed in as <account> (<method>).`, exit 1 when not
/// signed in.
fn antigravity(stdout: &str, stderr: &str, exit: Option<i32>) -> Option<SignInState> {
    let all = format!("{stdout}\n{stderr}");
    if exit == Some(1) && all.to_lowercase().contains("not signed in") {
        return Some(SignInState::SignedOut);
    }
    if exit != Some(0) {
        return None;
    }
    let line = all
        .lines()
        .find_map(|l| l.trim().strip_prefix("Signed in as "))?;
    let line = line.trim_end_matches('.');
    let (account, plan) = match line.rsplit_once(" (") {
        Some((account, method)) => (account, Some(method.trim_end_matches(')'))),
        None => (line, None),
    };
    let label = |s: &str| Some(s.trim().to_owned()).filter(|s| !s.is_empty());
    Some(SignInState::SignedIn {
        account: label(account),
        plan: plan.and_then(label),
    })
}

/// `opencode auth list --format json`: the integrations with a credential, `[]` for none.
/// Under the scrubbed environment a launch gets, only stored credentials are listed.
fn opencode(stdout: &str, exit: Option<i32>) -> Option<SignInState> {
    if exit != Some(0) {
        return None;
    }
    let Value::Array(integrations) = json(stdout, '[', ']')? else {
        return None;
    };
    let names: Vec<String> = integrations
        .iter()
        .filter_map(|integration| {
            text_field(integration, "name").or_else(|| text_field(integration, "id"))
        })
        .collect();
    if names.is_empty() {
        return Some(SignInState::SignedOut);
    }
    let from_environment = integrations.iter().all(|integration| {
        integration
            .get("connections")
            .and_then(Value::as_array)
            .is_some_and(|c| c.iter().all(|c| c.get("type") == Some(&"env".into())))
    });
    Some(SignInState::SignedIn {
        account: Some(names.join(", ")),
        plan: from_environment.then(|| "environment".to_owned()),
    })
}

/// Runs `program`'s status command with the environment a subscription launch gets, standard
/// input closed and its process group killed after `timeout`. Blocks: call it off the UI
/// thread.
pub fn check_sign_in(provider: Provider, program: &Path, timeout: Duration) -> SignInState {
    let mut command = Command::new(program);
    command.args(provider.status());
    crate::child_env::baseline(&mut command);
    for name in super::config::sign_in_variables(provider) {
        if let Some(value) = std::env::var_os(name) {
            command.env(name, value);
        }
    }
    command
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    crate::proc_group::own_group(&mut command);
    let status_line = provider.command_line(provider.status());
    let Ok(mut child) = command.spawn() else {
        return SignInState::Unknown(format!("`{status_line}` did not start. {}", hint(provider)));
    };
    let stdout = drain(child.stdout.take());
    let stderr = drain(child.stderr.take());
    let deadline = Instant::now() + timeout;
    let exit = loop {
        match child.try_wait() {
            Ok(Some(status)) => break Some(status),
            Ok(None) if Instant::now() < deadline => std::thread::sleep(Duration::from_millis(20)),
            Ok(None) | Err(_) => break None,
        }
    };
    // Also ends what it started (`OpenCode`'s private server), which may hold the pipes open.
    crate::proc_group::kill_group(child.id());
    let _ = child.wait();
    let (stdout, stderr) = (
        stdout.join().unwrap_or_default(),
        stderr.join().unwrap_or_default(),
    );
    match exit {
        Some(status) => sign_in_state(provider, &stdout, &stderr, status.code()),
        None => SignInState::Unknown(format!(
            "`{status_line}` did not answer within {} s. {}",
            timeout.as_secs(),
            hint(provider)
        )),
    }
}

/// Reads a pipe to its end (up to [`OUTPUT_LIMIT`]) on its own thread, so neither pipe can
/// fill and stall the CLI.
fn drain(pipe: Option<impl Read + Send + 'static>) -> std::thread::JoinHandle<String> {
    std::thread::spawn(move || {
        let mut bytes = Vec::new();
        if let Some(pipe) = pipe {
            let _ = pipe.take(OUTPUT_LIMIT).read_to_end(&mut bytes);
        }
        String::from_utf8_lossy(&bytes).into_owned()
    })
}
