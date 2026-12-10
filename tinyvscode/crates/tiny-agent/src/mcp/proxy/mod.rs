//! `tinyeditor --mcp`: the stdio MCP server an agent starts, which forwards tool calls to the window.
//!
//! It answers `initialize` and `ping` itself. The live workspace answers `tools/list`; the
//! personal tool index also supports discovery while no workspace host is listening. The proxy
//! checks every `tools/call` against the tool table. A valid call goes to the window socket found
//! for the current folder at that call, as the same request with one addition: the client the
//! agent named in `initialize` (`clientInfo`) under `params._meta["tinyeditor/client"]`
//! ([`CLIENT_META_KEY`]), so the window can show who acts. The proxy always sets or removes that
//! key itself, so an agent cannot name another client. The window's reply line goes back unchanged. With no window, the call's result is `isError: true` and names the folder
//! to open; a window that opens later is found on the next call.
//!
//! The connection to a window stays open while discovery keeps choosing the same socket, so the
//! window's run-once search pages survive from one call to the next. When discovery chooses
//! another socket (a newer window), the proxy connects to it. A socket that refuses the
//! connection, or is gone, is skipped for the next candidate ([`socket::candidates`]: same folder,
//! then folders above, newest first): a window killed without cleanup leaves its file. Nothing is
//! deleted. Catalog discovery uses a separate connection so it does not lose cached search pages.
//! A call is sent again only when it
//! could not be written to a kept connection; once written, a lost reply is reported, never
//! retried, since the window may have applied it.

use std::io::{self, BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};

use serde_json::{Map, Value, json};

use crate::local_ipc::LocalStream;
use crate::mcp::{Step, answer_common_with, initialize_client};
use crate::plugin_tools;
use crate::rpc;
use crate::socket::{self, SOCKET_ENV};
use crate::tools::{self, error_result};
use crate::window::{CLIENT_META_KEY, ClientInfo};

mod catalog;
mod concurrent;

/// Runs the proxy on `stdin` and `stdout` until the agent closes `stdin`, watching `stdin` while a
/// `tools/call` is forwarded so `notifications/cancelled` and a disconnect reach the window's call
/// at once. `home` is the app's home folder (holding `run/`), `cwd` the folder whose window serves
/// the calls; `TINYEDITOR_SOCKET`, when set, names the socket instead.
pub fn run_proxy_concurrent(
    stdin: impl Read + Send,
    mut stdout: impl Write,
    home: &Path,
    cwd: &Path,
) -> io::Result<()> {
    let socket = std::env::var_os(SOCKET_ENV)
        .filter(|value| !value.is_empty())
        .map(PathBuf::from);
    Proxy::new(home, cwd, socket).run_concurrent(stdin, &mut stdout)
}

/// The proxy's state: where to look for a window, and the kept connection.
pub struct Proxy {
    home: PathBuf,
    cwd: PathBuf,
    socket: Option<PathBuf>,
    connection: Option<Connection>,
    client: Option<ClientInfo>,
}

struct Connection {
    path: PathBuf,
    reader: BufReader<LocalStream>,
}

pub(crate) fn connect_local(path: &Path) -> io::Result<LocalStream> {
    LocalStream::connect(path).map_err(|err| {
        let kind = err
            .chain()
            .find_map(|cause| cause.downcast_ref::<io::Error>().map(io::Error::kind))
            .unwrap_or(io::ErrorKind::Other);
        io::Error::new(kind, format!("{err:#}"))
    })
}

/// Why a call did not reach the window, or got no reply.
enum Failure {
    /// No window listens there (connection refused, or no file): try the next candidate.
    Absent(io::Error),
    /// Nothing was sent: safe to try another connection.
    NotSent(io::Error),
    /// Sent; the reply was lost. The window may have applied the call.
    Lost(io::Error),
}

impl Proxy {
    /// A proxy for `cwd`; `socket` names the window socket directly instead of discovering it.
    pub fn new(home: &Path, cwd: &Path, socket: Option<PathBuf>) -> Self {
        Self {
            home: home.to_owned(),
            cwd: cwd.to_owned(),
            socket,
            connection: None,
            client: None,
        }
    }

    /// Answers every line of `reader` on `writer` until the end of the input.
    pub fn run(&mut self, reader: &mut impl BufRead, writer: &mut impl Write) -> io::Result<()> {
        while let Some(line) = rpc::read_line(reader)? {
            if let Some(reply) = self.answer(&line) {
                rpc::write_message(writer, &reply)?;
            }
        }
        Ok(())
    }

    /// The reply to one line from the agent, if any.
    pub fn answer(&mut self, line: &str) -> Option<Value> {
        let message = rpc::parse(line);
        if let Some(catalog) = self.live_catalog(&message, line) {
            return Some(catalog);
        }
        if let Some(client) = initialize_client(&message) {
            self.client = client;
        }
        let dynamic = plugin_tools::load_index(&self.home);
        match answer_common_with(message, &dynamic, &[]) {
            Step::Reply(reply) => Some(reply),
            Step::Silent => None,
            Step::Call { id, mut params } => Some(
                if let Err(error) = tools::check_call_any(&params, &dynamic) {
                    rpc::error_response(id, &error)
                } else {
                    let modern =
                        crate::mcp::version::mode(&id, "tools/call", &params).unwrap_or(false);
                    set_client_meta(&mut params, self.client.as_ref());
                    let request = json!({ "jsonrpc": "2.0", "id": id, "method": "tools/call", "params": params });
                    let mut reply = self.forward(id, &request.to_string());
                    if modern
                        && let Some(res) = reply.get_mut("result").filter(|v| v.is_object())
                        && res.get("resultType").is_none()
                    {
                        res["resultType"] = json!("complete");
                    }
                    reply
                },
            ),
        }
    }

    /// The client learned from the last `initialize`; `None` before one.
    pub fn client(&self) -> Option<&ClientInfo> {
        self.client.as_ref()
    }

    fn forward(&mut self, id: Value, line: &str) -> Value {
        let candidates = match self.targets() {
            Ok(candidates) => candidates,
            Err(err) => return rpc::response(id, error_result(&format!("{err:#}"))),
        };
        let mut absent = Vec::new();
        for path in candidates {
            match self.try_window(&path, line) {
                Ok(reply) => return reply,
                Err(Failure::Absent(err)) => absent.push((path, err)),
                Err(Failure::NotSent(err)) => {
                    return rpc::response(id, error_result(&self.unreachable(&path, &err)));
                }
                Err(Failure::Lost(err)) => {
                    self.connection = None;
                    let text = format!(
                        "The tinyeditor window at {} closed the connection before answering ({err}). The call may or \
                         may not have been applied: check with `read` or `context` before repeating it.",
                        path.display()
                    );
                    return rpc::response(id, error_result(&text));
                }
            }
        }
        let text = match absent.as_slice() {
            [] => self.no_window(),
            [(path, err)] if self.socket.is_some() => self.unreachable(path, err),
            stale => format!(
                "{} {} socket file(s) were found, but no window answers on them (a window that was killed leaves its \
                 file): {}.",
                self.no_window(),
                stale.len(),
                stale
                    .iter()
                    .map(|(path, _)| path.display().to_string())
                    .collect::<Vec<_>>()
                    .join(", ")
            ),
        };
        rpc::response(id, error_result(&text))
    }

    /// The sockets to try, in order: the explicit socket override first, followed by any
    /// discovered workspace sockets (deduplicated) so persistent shells reattached after a
    /// window restart seamlessly find the new window serving the same folder.
    fn targets(&self) -> anyhow::Result<Vec<PathBuf>> {
        let mut out = Vec::new();
        if let Some(path) = &self.socket {
            out.push(path.clone());
        }
        match socket::candidates(&self.home, &self.cwd) {
            Ok(found) => {
                for cand in found {
                    if !out.contains(&cand) {
                        out.push(cand);
                    }
                }
            }
            Err(err) if out.is_empty() => return Err(err),
            Err(_) => {}
        }
        Ok(out)
    }

    /// Sends `line` to the window at `path`: on the kept connection when it is to `path` (sent
    /// again on a new one only when it could not be written), else on a new connection, which
    /// replaces the kept one only once it is open.
    fn try_window(&mut self, path: &Path, line: &str) -> Result<Value, Failure> {
        if self.connection.as_ref().is_some_and(|c| c.path == path) {
            match self.exchange(line) {
                Err(Failure::NotSent(_)) => self.connection = None,
                outcome => return outcome,
            }
        }
        let stream = connect_local(path).map_err(|err| match err.kind() {
            io::ErrorKind::ConnectionRefused | io::ErrorKind::NotFound => Failure::Absent(err),
            _ => Failure::NotSent(err),
        })?;
        self.connection = Some(Connection {
            path: path.to_owned(),
            reader: BufReader::new(stream),
        });
        self.exchange(line)
    }

    /// Sends `line` on the kept connection and reads the reply line.
    fn exchange(&mut self, line: &str) -> Result<Value, Failure> {
        let Some(connection) = &mut self.connection else {
            return Err(Failure::NotSent(io::Error::from(
                io::ErrorKind::NotConnected,
            )));
        };
        let stream = connection.reader.get_mut();
        rpc::write_raw_line(stream, line).map_err(Failure::NotSent)?;
        let reply = match rpc::read_line(&mut connection.reader) {
            Ok(Some(reply)) => reply,
            Ok(None) => return Err(Failure::Lost(io::Error::from(io::ErrorKind::UnexpectedEof))),
            Err(err) => return Err(Failure::Lost(err)),
        };
        serde_json::from_str(&reply)
            .map_err(|err| Failure::Lost(io::Error::new(io::ErrorKind::InvalidData, err)))
    }

    fn no_window(&self) -> String {
        format!(
            "No tinyeditor window is open on {} or a folder above it. Ask the user to open the project folder in \
             tinyeditor, then call again.",
            self.cwd.display()
        )
    }

    fn unreachable(&self, path: &Path, err: &io::Error) -> String {
        let named = if self.socket.is_some() {
            format!(" ({SOCKET_ENV})")
        } else {
            String::new()
        };
        format!(
            "The tinyeditor window socket {}{named} does not answer ({err}); the window may have closed. Ask the user \
             to open {} in tinyeditor, then call again.",
            path.display(),
            self.cwd.display()
        )
    }
}

/// Sets `params._meta[CLIENT_META_KEY]` to `client`, or removes it when there is none, keeping
/// every other `_meta` entry (such as `progressToken`).
pub(crate) fn set_client_meta(params: &mut Map<String, Value>, client: Option<&ClientInfo>) {
    match (params.get_mut("_meta"), client) {
        (Some(Value::Object(meta)), Some(client)) => {
            meta.insert(CLIENT_META_KEY.into(), client.to_value());
        }
        (Some(Value::Object(meta)), None) => {
            meta.remove(CLIENT_META_KEY);
        }
        (_, Some(client)) => {
            params.insert(
                "_meta".into(),
                json!({ CLIENT_META_KEY: client.to_value() }),
            );
        }
        (_, None) => {}
    }
}
