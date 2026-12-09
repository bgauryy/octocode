//! Live workspace [`LocalStream`] serving with immediate `notifications/cancelled` propagation.

use std::collections::VecDeque;
use std::io::{self, BufReader};
use std::sync::{Arc, Mutex, mpsc};

use serde_json::Value;

use super::{Session, cancel_request_id, request_ids_match};
use crate::local_ipc::LocalStream;
use crate::rpc::{self, Incoming};
use crate::window::{CancelToken, Window};

#[derive(Default)]
struct LiveSocketCall {
    active: Option<(Value, CancelToken)>,
    pending_cancels: VecDeque<Value>,
    disconnected: bool,
}

impl LiveSocketCall {
    fn cancel_matching(&mut self, target: Option<Value>) {
        if let Some((active_id, token)) = &self.active
            && target
                .as_ref()
                .is_none_or(|req_id| request_ids_match(req_id, active_id))
        {
            token.cancel();
            return;
        }
        if let Some(req_id) = target {
            if self.pending_cancels.len() >= 64 {
                self.pending_cancels.pop_front();
            }
            self.pending_cancels.push_back(req_id);
        }
    }

    fn take_pre_cancelled(&mut self, id: &Value) -> bool {
        if let Some(pos) = self
            .pending_cancels
            .iter()
            .position(|queued| request_ids_match(queued, id))
        {
            self.pending_cancels.remove(pos);
            true
        } else {
            false
        }
    }
}

fn pump_local_reader(
    stream: LocalStream,
    call_state: &Arc<Mutex<LiveSocketCall>>,
    tx: &mpsc::Sender<io::Result<String>>,
) {
    let mut reader = BufReader::new(stream);
    loop {
        match rpc::read_line(&mut reader) {
            Ok(Some(raw)) => {
                if let Some(target) = cancel_request_id(&raw) {
                    if let Ok(mut guard) = call_state.lock() {
                        guard.cancel_matching(target);
                    }
                } else if tx.send(Ok(raw)).is_err() {
                    break;
                }
            }
            Ok(None) => {
                if let Ok(mut guard) = call_state.lock() {
                    guard.disconnected = true;
                    if let Some((_, token)) = &guard.active {
                        token.cancel();
                    }
                }
                break;
            }
            Err(err) => {
                if let Ok(mut guard) = call_state.lock() {
                    guard.disconnected = true;
                    if let Some((_, token)) = &guard.active {
                        token.cancel();
                    }
                }
                let _ = tx.send(Err(err));
                break;
            }
        }
    }
}

/// Serves one accepted [`LocalStream`] connection, propagating `notifications/cancelled`
/// and peer disconnect immediately to any in-flight tool call.
pub fn serve_local(stream: LocalStream, window: &mut impl Window) -> io::Result<()> {
    let mut writer = stream.try_clone()?;
    let call_state = Arc::new(Mutex::new(LiveSocketCall::default()));
    let (tx, rx) = mpsc::channel::<io::Result<String>>();

    std::thread::scope(|scope| {
        let state_reader = Arc::clone(&call_state);
        scope.spawn(move || pump_local_reader(stream, &state_reader, &tx));

        let mut session = Session::default();
        let mut outcome = Ok(());
        while let Ok(item) = rx.recv() {
            let raw = match item {
                Ok(raw) => raw,
                Err(err) => {
                    outcome = Err(err);
                    break;
                }
            };
            let peek = rpc::parse(&raw);
            let call_id = match &peek {
                Incoming::Request { id, method, .. }
                    if matches!(method.as_str(), "tools/call" | super::SYSTEM_NOTIFY_METHOD) =>
                {
                    Some(id.clone())
                }
                _ => None,
            };
            let token = CancelToken::new();
            if let Some(id) = &call_id {
                let skip = call_state.lock().map_or(true, |mut g| {
                    if g.disconnected || g.take_pre_cancelled(id) {
                        true
                    } else {
                        g.active = Some((id.clone(), token.clone()));
                        false
                    }
                });
                if skip {
                    continue;
                }
            }
            let reply = session.answer_cancellable(&raw, window, token.clone());
            let disconnected = call_state.lock().map_or(true, |mut g| {
                g.active = None;
                g.disconnected
            });
            if disconnected {
                break;
            }
            if call_id.is_some() && token.is_cancelled() {
                continue;
            }
            if let Some(reply) = reply
                && let Err(err) = rpc::write_message(&mut writer, &reply)
            {
                outcome = Err(err);
                break;
            }
        }
        let _ = writer.shutdown();
        outcome
    })
}

/// Serves one accepted Unix domain socket connection, propagating `notifications/cancelled`
/// and peer disconnect immediately to any in-flight tool call.
#[cfg(unix)]
pub fn serve_unix(
    stream: std::os::unix::net::UnixStream,
    window: &mut impl Window,
) -> io::Result<()> {
    serve_local(LocalStream::Unix(stream), window)
}
