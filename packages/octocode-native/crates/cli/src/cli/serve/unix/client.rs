//! The client side of a warm call: resolve the server for this call, start
//! it when none answers, send the request and print the reply.

use super::super::pool::ConfigStamps;
use super::frames::{ALIVE, MCP, MCP_ERROR, PREWARM, PROGRESS};
use super::identity::{
    call_identity, config_access, config_access_from_stamps, exe_identity, process_identity,
    served_env, server_key, workspace_of,
};
use super::sockets::{remove_if_ours, socket_for, socket_identity};
use super::startup::{Unstarted, start};
use super::surface::Surface;
use super::{MAX_REQUEST_BYTES, read_line_bounded, same_dir_form};
use crate::cli::interrupt::{Answered, CANCELLING, Interrupted, drain_after_interrupt};
use crate::cli::output::{Printed, progress_printer, stderr_is_terminal};
use octocode_contract_types::ErrorCode;
use octocode_io::http::READ_STALL;
use octocode_native::runtime::RuntimeError;
use octocode_native::runtime::error::McpResult;
use serde_json::Value;
use serde_json::json;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// Largest reply the client accepts from a server; a longer one falls back to
/// running the tool in this process, like any other failed exchange.
pub(super) const MAX_RESPONSE_BYTES: u64 = 64 * 1024 * 1024;

/// What a client waits past the server's request budget, so a server that
/// ran out of time has said so first.
const REPLY_MARGIN: std::time::Duration = std::time::Duration::from_secs(15);

/// Cooldown after a warm server fails to start before retrying, so a transient
/// startup stall does not disable warm routing for the rest of a long session.
#[cfg_attr(
    octocode_clippy_ratchet,
    expect(
        clippy::disallowed_methods,
        reason = "transient warm-server unavailability backoff window before retrying daemon connection"
    )
)]
pub(super) const UNAVAILABLE_COOLDOWN: std::time::Duration = std::time::Duration::from_secs(30);

/// How long a client waits for the reply: the budget of the server's
/// runtimes, which take the default request limits. Past it the call is
/// over; running it again in process would double the wait. Without a
/// budget, liveness alone bounds the wait: a server sends a frame at least
/// each [`HEARTBEAT`](super::frames::HEARTBEAT) while a call runs, and one
/// that sends nothing for [`READ_STALL`] is gone ([`exchange_line`]).
pub(super) fn reply_deadline() -> Option<std::time::Duration> {
    reply_deadline_for(octocode_runtime_base::execution::RequestLimits::default().timeout)
}

/// The reply wait for a server whose request budget is `budget`: past it by
/// [`REPLY_MARGIN`], or none when the server has none (the reply, the
/// server closing, or Ctrl-C ends the wait).
pub(super) fn reply_deadline_for(
    budget: Option<std::time::Duration>,
) -> Option<std::time::Duration> {
    budget.map(|budget| budget.saturating_add(REPLY_MARGIN))
}

/// Why an exchange with a server produced no printed call.
#[derive(Debug, PartialEq, Eq)]
pub(super) enum Failed {
    /// The server closed, refused, or sent no reply line: the call has not
    /// run here, so it runs in process.
    Fallback(String),
    /// The server accepted the request and then sent nothing, not even a
    /// heartbeat, for this long: it is stopped or hung. The call runs in
    /// process, and the server is left behind ([`discard_stalled`]).
    Stalled(std::time::Duration),
    /// No reply within the deadline.
    Deadline,
    /// Ctrl-C: the server was told to cancel, then drained or abandoned.
    Interrupted(Interrupted),
}

/// Run `tool` through the workspace's server when one is reachable or can
/// be started, and print it: the exit code. `None` means the caller runs it
/// in process, with `loaded` when no server was tried, so it reads the config
/// files once.
pub(in crate::cli) async fn call(
    tool: &str,
    input: &Value,
    mode: crate::cli::OutputMode,
    loaded: &mut Option<octocode_runtime_base::config::ConfigInput>,
) -> Option<u8> {
    let remote = Remote::resolve_cli(loaded, mode.json)?;
    match remote.call_cli(tool, input, mode, true).await? {
        Answered::Printed(printed) => Some((*printed).print()),
        Answered::Exit(code) => Some(code),
    }
}

impl Remote {
    /// Run the CLI call `tool` on the server, started when none answers:
    /// the call as printed in JSON or text (`json_out`), after the notices
    /// it raised (and, with `warn`, this configuration's warnings) on
    /// stderr, as in process. `None` means the caller runs it in process: no
    /// server started, or the exchange failed (both said on stderr).
    pub(in crate::cli) async fn call_cli(
        &self,
        tool: &str,
        input: &Value,
        mode: crate::cli::OutputMode,
        warn: bool,
    ) -> Option<Answered> {
        let json_out = mode.json;
        let (socket, identity) = self.current_route()?;
        let target = &self.target;
        let request = Request {
            tool,
            input,
            json_out,
            cwd: &target.cwd,
            env: &target.env,
            identity: &identity,
            process: &target.process,
            surface: Surface::Cli,
        };
        let req_line = request.line_with_lean(mode.lean);
        // An in-process call prints its configuration warnings at start.
        let warn = || {
            if warn {
                octocode_native::runtime::ToolRuntime::print_startup_diagnostics(&target.config);
            }
        };
        let deadline = reply_deadline();
        let mut bound = None;
        let mut exchanged = Err(Failed::Fallback(
            "it closed without a reply, or the reply was over the size limit".to_owned(),
        ));
        for attempt in 0..2 {
            let cancel = async {
                if tokio::signal::ctrl_c().await.is_err() {
                    std::future::pending::<()>().await;
                }
            };
            let mut stream = match self.connect_or_start(&socket, cancel).await {
                Ok(stream) => stream,
                Err(Unstarted::Cancelled) => return Some(Answered::Exit(130)),
                Err(Unstarted::SandboxBlocked) => return None,
                Err(Unstarted::Unavailable(reason)) => {
                    eprintln!(
                        "# octocode: warm server did not start ({reason}); running {tool} in process."
                    );
                    return None;
                }
            };
            bound = socket_identity(&socket);
            let interrupted = || {
                warn();
                eprintln!("{}", octocode_io::notice::as_note(CANCELLING));
            };
            let first = async {
                if tokio::signal::ctrl_c().await.is_err() {
                    std::future::pending::<()>().await;
                }
            };
            let print = progress_printer(stderr_is_terminal());
            match exchange_line(
                &mut stream,
                &req_line,
                deadline,
                READ_STALL,
                first,
                tokio::signal::ctrl_c(),
                interrupted,
                move |line: &str| {
                    if let Some(print) = &print {
                        print(line);
                    }
                },
            )
            .await
            {
                Ok(line) => {
                    exchanged = decode_cli_reply(&line);
                    break;
                }
                Err(WireFailed::ClosedBeforeFrame) if attempt == 0 => continue,
                Err(WireFailed::ClosedBeforeFrame) => break,
                Err(WireFailed::Failed(failed)) => {
                    exchanged = Err(failed);
                    break;
                }
            }
        }
        let (printed, notices) = match exchanged {
            Ok(reply) => (reply.printed, reply.notices),
            Err(Failed::Fallback(reason)) => {
                self.invalidate_stamps();
                eprintln!("# octocode: warm server failed ({reason}); running {tool} in process.");
                return None;
            }
            Err(Failed::Stalled(silence)) => {
                discard_stalled(&socket, bound);
                eprintln!(
                    "# octocode: warm server failed ({}); running {tool} in process.",
                    stalled_reason(silence)
                );
                return None;
            }
            Err(Failed::Interrupted(_)) => return Some(Answered::Exit(130)),
            Err(Failed::Deadline) => (
                Printed::finish(
                    tool,
                    Err(octocode_native::runtime::RuntimeError {
                        code: ErrorCode::Timeout,
                        message: format!(
                            "The warm server sent no {tool} reply within {} s; the call was not run again in process.",
                            deadline.unwrap_or_default().as_secs()
                        ),
                        payload: None,
                        validation_issues: None,
                    }),
                    json_out,
                    &serde_json::Value::Null,
                    None,
                ),
                Vec::new(),
            ),
        };
        warn();
        // What the call said on stderr while it ran, as in process.
        for notice in notices {
            eprintln!("{}", octocode_io::notice::as_note(&notice));
        }
        Some(Answered::Printed(Box::new(printed)))
    }
}

/// Leave a server that went silent behind: its socket is unlinked, so the
/// next call finds nothing there and starts a fresh server instead of
/// waiting out the same silence again. The process is not touched (it may
/// be stopped, not dead, and is not this client's to kill); a successor that
/// already rebound the path keeps it ([`remove_if_ours`]). `bound` is the
/// socket's identity taken when this client connected.
pub(super) fn discard_stalled(socket: &Path, bound: Option<(u64, u64)>) {
    remove_if_ours(socket, bound);
}

/// The reason a stalled server's call runs in process.
fn stalled_reason(silence: std::time::Duration) -> String {
    format!(
        "it sent nothing for {} s; its socket was dropped, so the next call starts a new server",
        silence.as_secs()
    )
}

struct SessionRoute {
    socket: PathBuf,
    identity: String,
    serves_warm: bool,
    stamps: ConfigStamps,
}

/// A resolved way to reach the warm server of one process: where it is,
/// and the identity every call and request of this process sends. The CLI
/// makes one for its call (and the pages it walks), resolved again when a
/// `.octocoderc` or `.env` file changes on disk; an MCP server keeps one
/// for its session, so its calls and its prewarm share one server, under
/// the configuration its runtime read at start
/// ([`Surface::rereads_config`]).
pub(in crate::cli) struct Remote {
    target: Target,
    session: std::sync::Mutex<SessionRoute>,
    /// Starts of the server are one at a time: the calls that wait find it
    /// started instead of each launching another.
    starting: tokio::sync::Mutex<()>,
    /// Cooldown deadline after a transient warm-server startup failure.
    cooldown_until: std::sync::Mutex<Option<std::time::Instant>>,
}

/// What a server made of an MCP call.
pub(in crate::cli) enum Warm {
    /// The call's MCP result, as the in-process server answers it.
    Answered(McpResult),
    /// The call is a protocol error (cancelled, closing), as in process.
    Ended(RuntimeError),
    /// No server answered: the caller runs the call in process, and states
    /// the reason when there is one.
    InProcess(Option<String>),
}

impl Remote {
    /// Resolve a CLI warm route, suppressing `warm server unavailable` stderr
    /// under `--json`.
    pub(in crate::cli) fn resolve_cli(
        loaded: &mut Option<octocode_runtime_base::config::ConfigInput>,
        json_out: bool,
    ) -> Option<Self> {
        Self::from_target(target_with_mode(Surface::Cli, loaded, json_out)?)
    }

    /// Reuse the MCP server's already-loaded
    /// [`ConfigOutput`](octocode_runtime_base::config::ConfigOutput) without
    /// reading or parsing the 4 configuration files a second time.
    pub(in crate::cli) fn resolve_mcp_with_config(
        config: &octocode_runtime_base::config::ConfigOutput,
    ) -> Option<Self> {
        Self::from_target(target_from_mcp_config(config)?)
    }

    pub(super) fn from_target(target: Target) -> Option<Self> {
        let stamps = ConfigStamps::capture(&target.config.home, Some(&target.cwd));
        let session = SessionRoute {
            socket: target.socket.clone(),
            identity: target.identity.clone(),
            serves_warm: true,
            stamps,
        };
        Some(Self {
            target,
            session: std::sync::Mutex::new(session),
            starting: tokio::sync::Mutex::new(()),
            cooldown_until: std::sync::Mutex::new(None),
        })
    }

    #[cfg(test)]
    pub(super) fn starting_mutex(&self) -> &tokio::sync::Mutex<()> {
        &self.starting
    }

    pub(super) fn in_cooldown_at(&self, now: std::time::Instant) -> bool {
        let mut guard = self
            .cooldown_until
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        match *guard {
            Some(until) if now < until => true,
            Some(_) => {
                *guard = None;
                false
            }
            None => false,
        }
    }

    pub(super) fn enter_cooldown_at(&self, now: std::time::Instant) {
        let mut guard = self
            .cooldown_until
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        *guard = Some(now + UNAVAILABLE_COOLDOWN);
    }

    fn invalidate_stamps(&self) {
        let mut session = self
            .session
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        session.stamps.invalidate();
    }

    /// The route a call takes now. An MCP session's is the one it started
    /// with; a CLI route checks the 4 config files' stamps
    /// (`symlink_metadata`, cheap) and recomputes `acquire_config_input` +
    /// `resolve_config` only when one changed.
    pub(super) fn current_route(&self) -> Option<(PathBuf, String)> {
        use octocode_runtime_base::config::{acquire_config_input, resolve_config};
        let mut session = self
            .session
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if !self.target.surface.rereads_config() || session.stamps.is_fresh() {
            return session
                .serves_warm
                .then(|| (session.socket.clone(), session.identity.clone()));
        }
        let input = acquire_config_input(
            self.target.env.clone(),
            self.target.cwd.clone(),
            self.target.os_home.clone(),
            self.target.surface.runtime(),
        );
        let config = resolve_config(&input);
        session.stamps = ConfigStamps::capture(&config.home, Some(&self.target.cwd));
        session.serves_warm = serves_warm(&config.resolved);
        if !session.serves_warm {
            return None;
        }
        session.identity = call_identity(&config);
        let key = server_key(
            &self.target.startup_exe,
            &self.target.workspace,
            &format!("{}\n{}", self.target.process, config_access(&input)),
        );
        if let Ok(socket) = socket_for(&key) {
            session.socket = socket;
        }
        Some((session.socket.clone(), session.identity.clone()))
    }

    /// A connection to the server, started when none answers; `cancel`
    /// stops the wait for a start. Refuses to respawn `current_exe()` if the
    /// binary on disk changed since startup.
    async fn connect_or_start(
        &self,
        socket: &Path,
        cancel: impl std::future::Future<Output = ()>,
    ) -> Result<tokio::net::UnixStream, Unstarted> {
        if let Some(stream) = connect(socket).await {
            return Ok(stream);
        }
        tokio::pin!(cancel);
        let _starting = tokio::select! {
            guard = self.starting.lock() => guard,
            () = &mut cancel => return Err(Unstarted::Cancelled),
        };
        if let Some(stream) = connect(socket).await {
            return Ok(stream);
        }
        if exe_identity().as_deref() != Some(self.target.startup_exe.as_str()) {
            return Err(Unstarted::Unavailable(
                "octocode-mcp binary changed on disk since startup".to_owned(),
            ));
        }
        start(socket, &self.target.workspace, cancel).await
    }

    /// Run the MCP call `tool` on the server. `cancelled` cancels it there;
    /// the progress it raises goes to the listener of the notice scope the
    /// caller runs in ([`octocode_io::notice::Scope::progress`]).
    pub(in crate::cli) async fn call_mcp(
        &self,
        tool: &str,
        input: &Value,
        cancelled: &tokio_util::sync::CancellationToken,
    ) -> Warm {
        if cancelled.is_cancelled() {
            return Warm::Ended(RuntimeError::cancelled());
        }
        if self.in_cooldown_at(std::time::Instant::now()) {
            return Warm::InProcess(None);
        }
        let Some((socket, identity)) = self.current_route() else {
            return Warm::InProcess(None);
        };
        let target = &self.target;
        let request = Request {
            tool,
            input,
            json_out: true,
            cwd: &target.cwd,
            env: &target.env,
            identity: &identity,
            process: &target.process,
            surface: Surface::Mcp,
        };
        let req_line = request.line();
        let mut bound = None;
        let mut raw_outcome = Err(Failed::Fallback(
            "it closed without a reply, or the reply was over the size limit".to_owned(),
        ));
        for attempt in 0..2 {
            let mut stream = match self.connect_or_start(&socket, cancelled.cancelled()).await {
                Ok(stream) => stream,
                Err(Unstarted::SandboxBlocked) => {
                    self.enter_cooldown_at(std::time::Instant::now());
                    return Warm::InProcess(None);
                }
                Err(Unstarted::Unavailable(reason)) => {
                    self.enter_cooldown_at(std::time::Instant::now());
                    return Warm::InProcess(Some(format!(
                        "warm server did not start ({reason}); running {tool} in process"
                    )));
                }
                Err(Unstarted::Cancelled) => return Warm::Ended(RuntimeError::cancelled()),
            };
            bound = socket_identity(&socket);
            let listener = octocode_io::notice::Scope::current().and_then(|scope| scope.progress());
            match exchange_line(
                &mut stream,
                &req_line,
                reply_deadline(),
                READ_STALL,
                cancelled.cancelled(),
                std::future::pending::<()>(),
                || {},
                move |line: &str| {
                    if let Some(listener) = &listener {
                        listener(line);
                    }
                },
            )
            .await
            {
                Ok(line) => {
                    raw_outcome = mcp_answer_from_line(&line);
                    break;
                }
                Err(WireFailed::ClosedBeforeFrame) if attempt == 0 => continue,
                Err(WireFailed::ClosedBeforeFrame) => break,
                Err(WireFailed::Failed(failed)) => {
                    raw_outcome = Err(failed);
                    break;
                }
            }
        }
        match raw_outcome {
            Ok(Some(answer)) => answer,
            Ok(None) => Warm::InProcess(Some(format!(
                "warm server sent no MCP result for {tool}; running it in process"
            ))),
            Err(Failed::Interrupted(_)) => Warm::Ended(RuntimeError::cancelled()),
            Err(Failed::Fallback(reason)) => Warm::InProcess(Some(format!(
                "warm server failed ({reason}); running {tool} in process"
            ))),
            Err(Failed::Stalled(silence)) => {
                discard_stalled(&socket, bound);
                Warm::InProcess(Some(format!(
                    "warm server failed ({}); running {tool} in process",
                    stalled_reason(silence)
                )))
            }
            // No budget is set, so no deadline passes; the reply wait is
            // bounded by the server's liveness alone.
            Err(Failed::Deadline) => Warm::InProcess(Some(format!(
                "warm server sent no {tool} reply in time; running it in process"
            ))),
        }
    }

    /// Ask the server to warm this session's workspace (a language-server
    /// start per top language, in the shared pool). `Err` (the reason): no
    /// server did it, so the caller warms its own.
    pub(in crate::cli) async fn prewarm(&self) -> Result<(), String> {
        if self.in_cooldown_at(std::time::Instant::now()) {
            return Err("no warm server".into());
        }
        let Some((socket, identity)) = self.current_route() else {
            return Err("no warm server".into());
        };
        let target = &self.target;
        let line = request_line(&json!({
            PREWARM: true,
            "surface": Surface::Mcp.as_str(),
            "cwd": target.cwd,
            "env": target.env,
            "identity": identity,
            "process": target.process,
        }));
        for attempt in 0..2 {
            let mut stream = match self
                .connect_or_start(&socket, std::future::pending::<()>())
                .await
            {
                Ok(stream) => stream,
                Err(Unstarted::SandboxBlocked) => {
                    self.enter_cooldown_at(std::time::Instant::now());
                    return Err("unix socket bind blocked by sandbox".into());
                }
                Err(Unstarted::Unavailable(reason)) => {
                    self.enter_cooldown_at(std::time::Instant::now());
                    return Err(format!("warm server did not start ({reason})"));
                }
                Err(Unstarted::Cancelled) => return Err("cancelled".into()),
            };
            let bound = socket_identity(&socket);
            match exchange_line(
                &mut stream,
                &line,
                reply_deadline(),
                READ_STALL,
                std::future::pending::<()>(),
                std::future::pending::<()>(),
                || {},
                |_| {},
            )
            .await
            {
                Ok(reply_line) => {
                    let parsed = serde_json::from_str::<Value>(&reply_line)
                        .map_err(|_| "the reply was not JSON".to_owned())?;
                    if let Some(reason) = parsed.get("fallback").and_then(Value::as_str) {
                        return Err(reason.to_owned());
                    }
                    return Ok(());
                }
                Err(WireFailed::ClosedBeforeFrame) if attempt == 0 => continue,
                Err(WireFailed::ClosedBeforeFrame) => {
                    return Err("warm server closed before replying".into());
                }
                Err(WireFailed::Failed(failed)) => {
                    if let Failed::Stalled(silence) = failed {
                        discard_stalled(&socket, bound);
                        return Err(stalled_reason(silence));
                    }
                    return Err(format!("{failed:?}"));
                }
            }
        }
        Err("warm server closed before replying".into())
    }
}

/// Fast-path MCP reply line decoder: extracts raw JSON payloads without
/// `serde_json::Value` tree parsing or re-serialization, falling back to
/// `Value` parsing for other key orders, `mcpError`, or `fallback`.
pub(super) fn mcp_answer_from_line(line: &str) -> Result<Option<Warm>, Failed> {
    let trimmed = line.trim_end_matches(['\r', '\n']);
    if let Some(rest) = trimmed
        .strip_prefix("{\"mcp\":{\"isError\":false,\"raw\":")
        .and_then(|body| body.strip_suffix("}}"))
        && !rest.is_empty()
        && serde_json::from_str::<serde::de::IgnoredAny>(rest).is_ok()
    {
        return Ok(Some(Warm::Answered(McpResult {
            text: rest.to_owned(),
            is_error: false,
        })));
    }
    if let Some(rest) = trimmed
        .strip_prefix("{\"mcp\":{\"isError\":true,\"raw\":")
        .and_then(|body| body.strip_suffix("}}"))
        && !rest.is_empty()
        && serde_json::from_str::<serde::de::IgnoredAny>(rest).is_ok()
    {
        return Ok(Some(Warm::Answered(McpResult {
            text: rest.to_owned(),
            is_error: true,
        })));
    }
    let parsed = serde_json::from_str::<Value>(line)
        .map_err(|_| Failed::Fallback("the reply was not JSON".to_owned()))?;
    if let Some(reason) = parsed.get("fallback").and_then(Value::as_str) {
        return Err(Failed::Fallback(reason.to_owned()));
    }
    Ok(mcp_answer(&parsed))
}

/// An MCP reply line as the call's answer; `None` when it is neither a
/// result nor a protocol error.
fn mcp_answer(reply: &Value) -> Option<Warm> {
    if let Some(result) = reply.get(MCP) {
        let is_error = result.get("isError")?.as_bool()?;
        let text = serde_json::to_string(result.get("raw")?).ok()?;
        return Some(Warm::Answered(McpResult { text, is_error }));
    }
    let error = reply.get(MCP_ERROR)?;
    Some(Warm::Ended(RuntimeError {
        code: serde_json::from_value(error.get("code")?.clone()).ok()?,
        message: error.get("message")?.as_str()?.to_owned(),
        payload: None,
        validation_issues: None,
    }))
}

/// A server's answer: the call as printed, and the notices it raised
/// ([`octocode_io::notice`]), which an in-process call prints on stderr.
#[derive(Debug, PartialEq, Eq)]
pub(super) struct Reply {
    pub(super) printed: Printed,
    pub(super) notices: Vec<String>,
}

/// One call as sent to a server.
pub(super) struct Request<'a> {
    pub(super) tool: &'a str,
    pub(super) input: &'a Value,
    /// The output mode the server renders in.
    pub(super) json_out: bool,
    /// The client's working directory: the server runs the call as a CLI
    /// started there.
    pub(super) cwd: &'a Path,
    /// The client's environment ([`served_env`]): the call runs with it.
    /// The socket is the owner's only, so its secrets stay with the user.
    pub(super) env: &'a BTreeMap<String, String>,
    /// The client's [`call_identity`]: the server answers only under it.
    pub(super) identity: &'a str,
    /// The client's [`process_identity`]: the server answers only when its
    /// own process environment is the same.
    pub(super) process: &'a str,
    /// The surface whose runtime answers, and in whose reply form.
    pub(super) surface: Surface,
}

impl Request<'_> {
    /// The request as its one line.
    pub(super) fn line(&self) -> String {
        self.line_with_lean(false)
    }

    fn line_with_lean(&self, lean: bool) -> String {
        let mut message = json!({
            "tool": self.tool,
            "input": self.input,
            "json": self.json_out,
            "cwd": self.cwd,
            "env": self.env,
            "identity": self.identity,
            "process": self.process,
            "surface": self.surface.as_str(),
        });
        if lean {
            message["lean"] = Value::Bool(true);
        }
        request_line(&message)
    }
}

/// `request` as the one line a server reads.
fn request_line(request: &Value) -> String {
    let mut line = request.to_string();
    line.push('\n');
    line
}

/// Where and as what a call goes to a server.
pub(super) struct Target {
    pub(super) socket: PathBuf,
    /// The working directory, in its symlink-resolved form.
    pub(super) cwd: PathBuf,
    /// The directory a newly started server runs in.
    pub(super) workspace: PathBuf,
    pub(super) os_home: PathBuf,
    pub(super) surface: Surface,
    pub(super) startup_exe: String,
    pub(super) env: BTreeMap<String, String>,
    pub(super) identity: String,
    pub(super) process: String,
    /// The configuration this call resolved, for its warnings.
    pub(super) config: octocode_runtime_base::config::ConfigOutput,
}

/// Whether a call may run on a warm server, which keeps what one call computed
/// for the next: storage persists and caching is on (`storage.cache`). With
/// either off the call runs in process, starting and reusing no server.
pub(super) fn serves_warm(resolved: &octocode_runtime_base::config::ResolvedConfig) -> bool {
    use octocode_runtime_base::config::{is_cache_enabled, is_persistent_storage_enabled};
    is_persistent_storage_enabled(resolved) && is_cache_enabled(resolved)
}

fn target_with_mode(
    surface: Surface,
    loaded: &mut Option<octocode_runtime_base::config::ConfigInput>,
    json_out: bool,
) -> Option<Target> {
    use octocode_runtime_base::config::{acquire_config_input, resolve_config};
    let given = std::env::current_dir().ok()?;
    let cwd = same_dir_form(&given);
    let os_home = std::env::home_dir()?;
    let env = served_env(octocode_io::env::vars_lossy());
    let input = acquire_config_input(env.clone(), cwd.clone(), os_home.clone(), surface.runtime());
    let config = resolve_config(&input);
    if !serves_warm(&config.resolved) || !super::sandbox::identifiable() {
        *loaded = (given == cwd).then_some(input);
        return None;
    }
    let identity = call_identity(&config);
    let process = process_identity(&env);
    let workspace = workspace_of(&cwd);
    let startup_exe = exe_identity()?;
    let key = server_key(
        &startup_exe,
        &workspace,
        &format!("{process}\n{}", config_access(&input)),
    );
    let socket = match socket_for(&key) {
        Ok(socket) => socket,
        Err(reason) => {
            if surface == Surface::Cli && !json_out {
                eprintln!("# octocode: warm server unavailable ({reason}); running in process.");
            }
            *loaded = (given == cwd).then_some(input);
            return None;
        }
    };
    Some(Target {
        socket,
        cwd,
        workspace,
        os_home,
        surface,
        startup_exe,
        env,
        identity,
        process,
        config,
    })
}

fn target_from_mcp_config(config: &octocode_runtime_base::config::ConfigOutput) -> Option<Target> {
    let given = std::env::current_dir().ok()?;
    let cwd = same_dir_form(&given);
    if given != cwd {
        return target_with_mode(Surface::Mcp, &mut None, true);
    }
    if !serves_warm(&config.resolved) || !super::sandbox::identifiable() {
        return None;
    }
    let os_home = std::env::home_dir()?;
    let env = served_env(octocode_io::env::vars_lossy());
    let identity = call_identity(config);
    let process = process_identity(&env);
    let workspace = workspace_of(&cwd);
    let startup_exe = exe_identity()?;
    let stamps = ConfigStamps::capture(&config.home, Some(&cwd));
    let access = config_access_from_stamps(&stamps, &cwd, &os_home);
    let key = server_key(&startup_exe, &workspace, &format!("{process}\n{access}"));
    let socket = socket_for(&key).ok()?;
    Some(Target {
        socket,
        cwd,
        workspace,
        os_home,
        surface: Surface::Mcp,
        startup_exe,
        env,
        identity,
        process,
        config: config.clone(),
    })
}

/// `awaited`, or [`Failed::Deadline`] once `deadline` passes; with none,
/// `awaited` alone decides.
async fn within<T>(
    deadline: Option<std::time::Duration>,
    awaited: impl std::future::Future<Output = Result<T, Failed>>,
) -> Result<T, Failed> {
    match deadline {
        Some(deadline) => tokio::time::timeout(deadline, awaited)
            .await
            .map_err(|_| Failed::Deadline)?,
        None => awaited.await,
    }
}

pub(super) enum WireFailed {
    /// Socket closed with 0 bytes before any frame arrived (for a normal-sized
    /// request), so a caller may retry `connect_or_start` once.
    ClosedBeforeFrame,
    Failed(Failed),
}

pub(super) fn decode_cli_reply(line: &str) -> Result<Reply, Failed> {
    let trimmed = line.trim_end_matches(['\r', '\n']);
    if let Some(rest) = trimmed.strip_prefix("{\"exit\":")
        && let Some((exit_str, rest)) =
            rest.split_once(",\"json\":true,\"notices\":[],\"rawBody\":")
        && let Ok(exit) = exit_str.parse::<u8>()
        && let Some(raw_body) = rest.strip_suffix('}')
        && !raw_body.is_empty()
        && serde_json::from_str::<serde::de::IgnoredAny>(raw_body).is_ok()
    {
        return Ok(Reply {
            printed: Printed {
                exit,
                body: raw_body.to_owned(),
                json: true,
                error_text: None,
                notes: None,
                continued: None,
            },
            notices: Vec::new(),
        });
    }
    let fallback = |reason: &str| Failed::Fallback(reason.to_owned());
    let reply =
        serde_json::from_str::<Value>(line).map_err(|_| fallback("the reply was not JSON"))?;
    if let Some(reason) = reply.get("fallback").and_then(Value::as_str) {
        return Err(fallback(reason));
    }
    let notices = reply["notices"]
        .as_array()
        .map(|notices| {
            notices
                .iter()
                .filter_map(Value::as_str)
                .map(str::to_owned)
                .collect()
        })
        .unwrap_or_default();
    let printed =
        Printed::from_json(reply).ok_or_else(|| fallback("the reply was not a printed call"))?;
    Ok(Reply { printed, notices })
}

/// Send one request and read the printed call back: [`exchange_value`]
/// decoded as a CLI reply.
#[cfg(test)]
pub(super) async fn exchange(
    stream: &mut tokio::net::UnixStream,
    request: &Request<'_>,
    deadline: Option<std::time::Duration>,
    silence: std::time::Duration,
    first: impl std::future::Future<Output = ()>,
    second: impl std::future::Future,
    interrupted: impl FnOnce(),
    progress: impl FnMut(&str),
) -> Result<Reply, Failed> {
    let reply = exchange_value(
        stream,
        &request.line(),
        deadline,
        silence,
        first,
        second,
        interrupted,
        progress,
    )
    .await?;
    let notices = reply["notices"]
        .as_array()
        .map(|notices| {
            notices
                .iter()
                .filter_map(Value::as_str)
                .map(str::to_owned)
                .collect()
        })
        .unwrap_or_default();
    let printed = Printed::from_json(reply)
        .ok_or_else(|| Failed::Fallback("the reply was not a printed call".to_owned()))?;
    Ok(Reply { printed, notices })
}

pub(super) async fn exchange_line(
    stream: &mut tokio::net::UnixStream,
    line: &str,
    deadline: Option<std::time::Duration>,
    silence: std::time::Duration,
    first: impl std::future::Future<Output = ()>,
    second: impl std::future::Future,
    interrupted: impl FnOnce(),
    mut progress: impl FnMut(&str),
) -> Result<String, WireFailed> {
    use tokio::io::{AsyncReadExt, AsyncWriteExt, BufReader};
    let can_retry_eof = line.len() as u64 <= MAX_REQUEST_BYTES;
    let (read, mut write) = stream.split();
    if let Err(error) = write.write_all(line.as_bytes()).await {
        return Err(if can_retry_eof {
            WireFailed::ClosedBeforeFrame
        } else {
            WireFailed::Failed(Failed::Fallback(format!("request not sent: {error}")))
        });
    }
    let mut reader = BufReader::new(read);
    let mut saw_frame = false;
    // Frames come first, one per line; the line that is not one is the
    // reply. The deadline covers the whole wait, frames included; the
    // silence, each line.
    let awaited = async {
        loop {
            let next = read_line_bounded(&mut reader, MAX_RESPONSE_BYTES);
            let Some(frame_line) =
                tokio::time::timeout_at(tokio::time::Instant::now() + silence, next)
                    .await
                    .map_err(|_| Failed::Stalled(silence))?
            else {
                return Err(Failed::Fallback(
                    "it closed without a reply, or the reply was over the size limit".to_owned(),
                ));
            };
            saw_frame = true;
            let trimmed = frame_line.trim_start();
            // Only `{"progress":...}` and `{"alive":...}` are non-terminal
            // control frames (`frames.rs`); short-circuit every reply line
            // (`{"exit":...}`, `{"mcp":...}`, `{"mcpError":...}`, `{"fallback":...}`,
            // `{"prewarmed":...}`) directly to its decoder without parsing
            // the full JSON payload into `serde_json::Value` here.
            if !trimmed.starts_with("{\"progress\":") && !trimmed.starts_with("{\"alive\":") {
                break Ok::<String, Failed>(frame_line);
            }
            let parsed = serde_json::from_str::<Value>(&frame_line)
                .map_err(|_| Failed::Fallback("the reply was not JSON".to_owned()))?;
            if let Some(text) = parsed.get(PROGRESS).and_then(Value::as_str) {
                progress(text);
            } else if parsed.get(ALIVE).is_none() {
                break Ok::<String, Failed>(frame_line);
            }
        }
    };
    tokio::select! {
        awaited = within(deadline, awaited) => match awaited {
            Ok(reply_line) => Ok(reply_line),
            Err(Failed::Fallback(_)) if !saw_frame && can_retry_eof => Err(WireFailed::ClosedBeforeFrame),
            Err(failed) => Err(WireFailed::Failed(failed)),
        },
        () = first => {
            interrupted();
            let _ = write.shutdown().await;
            let finished = async {
                let mut rest = (&mut reader).take(MAX_RESPONSE_BYTES);
                let _ = tokio::io::copy(&mut rest, &mut tokio::io::sink()).await;
            };
            Err(WireFailed::Failed(Failed::Interrupted(
                drain_after_interrupt(finished, second).await,
            )))
        }
    }
}

/// Send the request `line` and read the reply line back within `deadline`,
/// or with none for as long as the server keeps the connection and says
/// something at least each `silence`: progress and heartbeat frames count,
/// so a long call is waited for and a server that went silent (stopped,
/// hung) is a fallback. `first` is the first interrupt (a Ctrl-C, an MCP
/// cancel): it calls `interrupted`, closes the request side (the server
/// cancels), then waits for the server to finish unless `second` arrives
/// first. Each progress frame the server sends while the call runs goes to
/// `progress` as it arrives. A `fallback` reply is [`Failed::Fallback`].
#[cfg(test)]
pub(super) async fn exchange_value(
    stream: &mut tokio::net::UnixStream,
    line: &str,
    deadline: Option<std::time::Duration>,
    silence: std::time::Duration,
    first: impl std::future::Future<Output = ()>,
    second: impl std::future::Future,
    interrupted: impl FnOnce(),
    progress: impl FnMut(&str),
) -> Result<Value, Failed> {
    let fallback = |reason: &str| Failed::Fallback(reason.to_owned());
    let reply_line = match exchange_line(
        stream,
        line,
        deadline,
        silence,
        first,
        second,
        interrupted,
        progress,
    )
    .await
    {
        Ok(line) => line,
        Err(WireFailed::ClosedBeforeFrame) => {
            return Err(fallback(
                "it closed without a reply, or the reply was over the size limit",
            ));
        }
        Err(WireFailed::Failed(failed)) => return Err(failed),
    };
    let reply = serde_json::from_str::<Value>(&reply_line)
        .map_err(|_| fallback("the reply was not JSON"))?;
    if let Some(reason) = reply.get("fallback").and_then(Value::as_str) {
        return Err(fallback(reason));
    }
    Ok(reply)
}

pub(super) async fn connect(socket: &Path) -> Option<tokio::net::UnixStream> {
    tokio::net::UnixStream::connect(socket).await.ok()
}
