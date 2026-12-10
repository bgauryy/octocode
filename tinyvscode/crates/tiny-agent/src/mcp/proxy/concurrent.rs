//! Multiplexed `Proxy::run_concurrent` loop: monitors `stdin` while a forwarded
//! `tools/call` awaits its window reply, propagating `notifications/cancelled` and `stdin`
//! disconnect immediately to the window endpoint.

use std::io::{self, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::mpsc;

use serde_json::{Value, json};

use super::{Proxy, connect_local, set_client_meta};
use crate::local_ipc::LocalStream;
use crate::mcp::{
    Step, answer_common_with, cancel_request_id, initialize_client, request_ids_match,
};
use crate::plugin_tools;
use crate::rpc;
use crate::tools::{self, error_result};

enum LoopEvent {
    StdinLine(String),
    StdinClosed(io::Result<()>),
    WindowLine(u64, String),
    WindowClosed(u64, io::Result<()>),
}

struct LiveWindow {
    generation: u64,
    path: PathBuf,
    writer: LocalStream,
}

impl Proxy {
    /// Runs the proxy while concurrently watching `stdin` so mid-call cancellations and
    /// client disconnects abort active window searches immediately.
    pub fn run_concurrent(
        &mut self,
        stdin: impl Read + Send,
        writer: &mut impl Write,
    ) -> io::Result<()> {
        let (tx, rx) = mpsc::channel::<LoopEvent>();
        let mut active_win: Option<LiveWindow> = None;
        let mut in_flight: Vec<(Value, PathBuf)> = Vec::new();
        let mut next_gen = 0u64;

        std::thread::scope(|scope| {
            let tx_stdin = tx.clone();
            scope.spawn(move || pump_stdin(stdin, &tx_stdin));

            let mut outcome = Ok(());
            while let Ok(event) = rx.recv() {
                match event {
                    LoopEvent::StdinLine(line) => {
                        if let Some(target) = cancel_request_id(&line) {
                            forward_cancel(&mut active_win, &mut in_flight, target.as_ref(), &line);
                            continue;
                        }
                        if let Some(reply) = self.handle_stdin_line(
                            &line,
                            &mut active_win,
                            &mut in_flight,
                            &mut next_gen,
                            &tx,
                        ) && let Err(err) = rpc::write_message(writer, &reply)
                        {
                            outcome = Err(err);
                            break;
                        }
                    }
                    LoopEvent::StdinClosed(res) => {
                        outcome = res;
                        break;
                    }
                    LoopEvent::WindowLine(gen_id, reply_line) => {
                        if active_win.as_ref().is_none_or(|w| w.generation != gen_id) {
                            continue;
                        }
                        if let Ok(reply) = serde_json::from_str::<Value>(&reply_line) {
                            if let Some(id) = reply.get("id") {
                                in_flight.retain(|(pending, _)| !request_ids_match(pending, id));
                            }
                            if let Err(err) = rpc::write_message(writer, &reply) {
                                outcome = Err(err);
                                break;
                            }
                        }
                    }
                    LoopEvent::WindowClosed(gen_id, err_res) => {
                        if active_win.as_ref().is_none_or(|w| w.generation != gen_id) {
                            continue;
                        }
                        active_win = None;
                        for (id, path) in in_flight.drain(..) {
                            let reason = match &err_res {
                                Ok(()) => "unexpected EOF".to_owned(),
                                Err(err) => err.to_string(),
                            };
                            let text = format!(
                                "The tinyeditor window at {} closed the connection before answering ({reason}). \
                                 The call may or may not have been applied: check with `read` or `context` before repeating it.",
                                path.display()
                            );
                            let reply = rpc::response(id, error_result(&text));
                            if let Err(err) = rpc::write_message(writer, &reply) {
                                outcome = Err(err);
                                break;
                            }
                        }
                    }
                }
            }
            if let Some(win) = active_win.take() {
                let _ = win.writer.shutdown();
            }
            outcome
        })
    }

    fn handle_stdin_line(
        &mut self,
        line: &str,
        active_win: &mut Option<LiveWindow>,
        in_flight: &mut Vec<(Value, PathBuf)>,
        next_gen: &mut u64,
        tx: &mpsc::Sender<LoopEvent>,
    ) -> Option<Value> {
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
            Step::Call { id, mut params } => {
                if let Err(error) = tools::check_call_any(&params, &dynamic) {
                    return Some(rpc::error_response(id, &error));
                }
                set_client_meta(&mut params, self.client.as_ref());
                let request = json!({
                    "jsonrpc": "2.0",
                    "id": id,
                    "method": "tools/call",
                    "params": params,
                });
                self.dispatch_async(
                    id,
                    &request.to_string(),
                    active_win,
                    in_flight,
                    next_gen,
                    tx,
                )
            }
        }
    }

    fn dispatch_async(
        &self,
        id: Value,
        line: &str,
        active_win: &mut Option<LiveWindow>,
        in_flight: &mut Vec<(Value, PathBuf)>,
        next_gen: &mut u64,
        tx: &mpsc::Sender<LoopEvent>,
    ) -> Option<Value> {
        let mut candidates = match self.targets() {
            Ok(c) => c,
            Err(err) => return Some(rpc::response(id, error_result(&format!("{err:#}")))),
        };
        if !in_flight.is_empty()
            && let Some(win) = active_win.as_ref()
            && !candidates.contains(&win.path)
        {
            return Some(rpc::response(
                id,
                error_result(
                    "Workspace changed while requests are pending; wait for their results before retrying.",
                ),
            ));
        }
        if !in_flight.is_empty()
            && let Some(win) = active_win.as_ref()
        {
            candidates.retain(|path| path == &win.path);
        }
        let mut absent = Vec::new();
        for path in candidates {
            if let Some(win) = active_win.as_mut()
                && win.path == path
            {
                if write_raw_line(&mut win.writer, line).is_ok() {
                    in_flight.push((id, path));
                    return None;
                }
                let _ = win.writer.shutdown();
                return Some(rpc::response(
                    id,
                    error_result(
                        "Workspace connection failed; verify the operation before retrying.",
                    ),
                ));
            }
            match open_live_window(&path, next_gen, tx) {
                Ok(mut win) => match write_raw_line(&mut win.writer, line) {
                    Ok(()) => {
                        if let Some(old) = active_win.replace(win) {
                            let _ = old.writer.shutdown();
                        }
                        in_flight.push((id, path));
                        return None;
                    }
                    Err(err) => {
                        let _ = win.writer.shutdown();
                        return Some(rpc::response(
                            id,
                            error_result(&self.unreachable(&path, &err)),
                        ));
                    }
                },
                Err((true, err)) => absent.push((path, err)),
                Err((false, err)) => {
                    return Some(rpc::response(
                        id,
                        error_result(&self.unreachable(&path, &err)),
                    ));
                }
            }
        }
        let text = match absent.as_slice() {
            [] => self.no_window(),
            [(path, err)] if self.socket.is_some() => self.unreachable(path, err),
            stale => format!(
                "{} {} socket file(s) were found, but no window answers on them (a window that was killed leaves its file): {}.",
                self.no_window(),
                stale.len(),
                stale
                    .iter()
                    .map(|(p, _)| p.display().to_string())
                    .collect::<Vec<_>>()
                    .join(", ")
            ),
        };
        Some(rpc::response(id, error_result(&text)))
    }
}

fn forward_cancel(
    active_win: &mut Option<LiveWindow>,
    in_flight: &mut Vec<(Value, PathBuf)>,
    target: Option<&Value>,
    raw_line: &str,
) {
    let matches_active = in_flight
        .iter()
        .any(|(active_id, _)| target.is_none_or(|req| request_ids_match(req, active_id)));
    if matches_active {
        in_flight
            .retain(|(active_id, _)| target.is_some_and(|req| !request_ids_match(req, active_id)));
        if let Some(win) = active_win.as_mut() {
            let _ = write_raw_line(&mut win.writer, raw_line);
        }
    }
}

fn write_raw_line(stream: &mut LocalStream, line: &str) -> io::Result<()> {
    rpc::write_raw_line(stream, line)
}

fn open_live_window(
    path: &Path,
    next_gen: &mut u64,
    tx: &mpsc::Sender<LoopEvent>,
) -> Result<LiveWindow, (bool, io::Error)> {
    let writer = connect_local(path).map_err(|err| {
        let is_absent = matches!(
            err.kind(),
            io::ErrorKind::ConnectionRefused | io::ErrorKind::NotFound
        );
        (is_absent, err)
    })?;
    let reader_sock = writer.try_clone().map_err(|err| (false, err))?;
    *next_gen += 1;
    let gen_id = *next_gen;
    let tx_win = tx.clone();
    std::thread::Builder::new()
        .name("mcp-proxy-window".into())
        .spawn(move || pump_window(gen_id, reader_sock, &tx_win))
        .map_err(|err| (false, err))?;
    Ok(LiveWindow {
        generation: gen_id,
        path: path.to_owned(),
        writer,
    })
}

fn pump_stdin(stdin: impl Read, tx: &mpsc::Sender<LoopEvent>) {
    let mut reader = BufReader::new(stdin);
    loop {
        match rpc::read_line(&mut reader) {
            Ok(Some(line)) => {
                if tx.send(LoopEvent::StdinLine(line)).is_err() {
                    break;
                }
            }
            Ok(None) => {
                let _ = tx.send(LoopEvent::StdinClosed(Ok(())));
                break;
            }
            Err(err) => {
                let _ = tx.send(LoopEvent::StdinClosed(Err(err)));
                break;
            }
        }
    }
}

fn pump_window(gen_id: u64, sock: LocalStream, tx: &mpsc::Sender<LoopEvent>) {
    let mut reader = BufReader::new(sock);
    loop {
        match rpc::read_line(&mut reader) {
            Ok(Some(line)) => {
                if tx.send(LoopEvent::WindowLine(gen_id, line)).is_err() {
                    break;
                }
            }
            Ok(None) => {
                let _ = tx.send(LoopEvent::WindowClosed(gen_id, Ok(())));
                break;
            }
            Err(err) => {
                let _ = tx.send(LoopEvent::WindowClosed(gen_id, Err(err)));
                break;
            }
        }
    }
}
