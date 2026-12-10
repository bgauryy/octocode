use super::{
    BufReader, Context, LocalStream, Mutex, Result, State, ToolCall, ToolScope, Value, bail,
    ensure, ensure_active, json, rpc,
};

/// How long the editor may take to answer the metadata calls a turn makes before its first model
/// request (`context`, `tools/list`). They answer from memory in milliseconds; without a bound a
/// window that took the request and never replied would leave the turn silently pending.
const SETUP_REPLY_BOUND: std::time::Duration = if cfg!(test) {
    std::time::Duration::from_secs(5)
} else {
    std::time::Duration::from_secs(30)
};

/// Trust belongs to the attached workspace host and must match this session's pinned root.
pub(in crate::agent) fn trusted_workspace(
    scope: &ToolScope,
    connector: &mut Option<BufReader<LocalStream>>,
    state: &Mutex<State>,
) -> Result<bool> {
    if scope.socket.is_none() {
        return Ok(false);
    }
    let params = json!({"name":"context","arguments":{},"_meta":{"tinyeditor/client":{"name":scope.client_name}}});
    let response = connector_request(
        scope,
        connector,
        ("tools/call", &params, Some(SETUP_REPLY_BOUND)),
        state,
    )?;
    let payload = response["content"][0]["text"]
        .as_str()
        .context("Workspace context unavailable")?;
    let context: Value = serde_json::from_str(payload)?;
    Ok(context["restricted"] == false
        && context["root"].as_str().map(std::path::Path::new)
            == Some(std::path::Path::new(&scope.cwd)))
}

pub(super) fn connector_call(
    scope: &ToolScope,
    connector: &mut Option<BufReader<LocalStream>>,
    call: &ToolCall<'_>,
    state: &Mutex<State>,
) -> Result<Value> {
    let params = json!({"name":call.name,"arguments":call.args,"_meta":{"tinyeditor/client":{"name":scope.client_name}}});
    connector_request(scope, connector, ("tools/call", &params, None), state)
}

/// One request on the editor connector. Tool calls wait as long as their work takes (Stop
/// still ends them); setup calls pass a reply bound and fail visibly when the editor is silent.
fn connector_request(
    scope: &ToolScope,
    connector: &mut Option<BufReader<LocalStream>>,
    (method, params, bound): (&str, &Value, Option<std::time::Duration>),
    state: &Mutex<State>,
) -> Result<Value> {
    if connector.is_none() {
        let stream = LocalStream::connect(
            scope
                .socket
                .as_deref()
                .context("Editor workspace connector unavailable")?,
        )
        .context("The workspace editor connector is unavailable")?;
        let mut state = state.lock().expect("turn state mutex");
        ensure!(!state.cancelled, "Turn cancelled");
        state.tool_connection = Some(stream.try_clone()?);
        *connector = Some(BufReader::new(stream));
    }
    let reader = connector.as_mut().expect("initialized connector");
    let operation = (|| {
        let request =
            json!({"jsonrpc":"2.0","id":"tiny-agent-tool","method":method,"params":params});
        // Stop shuts down this exact connection even when it was opened by a preceding read.
        ensure_active(state)?;
        reader.get_ref().set_read_timeout(bound)?;
        rpc::write_message(reader.get_mut(), &request)
            .context("Could not send the workspace tool call")?;
        let line = rpc::read_line(reader)
            .map_err(|error| match error.kind() {
                std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut => anyhow::anyhow!(
                    "The editor did not answer `{method}` within {} s. Check that the tinyeditor window is open and responsive, then retry.",
                    bound.map_or(0, |b| b.as_secs())
                ),
                _ => error.into(),
            })?
            .context("Workspace connector closed; the tool outcome may be unknown")?;
        let IncomingResponse::Result(result) = incoming_result(&line)? else {
            bail!("The workspace connector refused the tool call");
        };
        Ok(result)
    })();
    if operation.is_err() {
        *connector = None;
        state
            .lock()
            .expect("turn state mutex")
            .tool_connection
            .take();
    }
    operation
}

enum IncomingResponse {
    Result(Value),
    Error,
}

fn incoming_result(line: &str) -> Result<IncomingResponse> {
    let rpc::Incoming::Response(reply) = rpc::parse(line) else {
        bail!("Invalid workspace connector response");
    };
    ensure!(
        reply["id"] == "tiny-agent-tool",
        "Unexpected workspace connector response ID"
    );
    Ok(reply
        .get("result")
        .cloned()
        .map_or(IncomingResponse::Error, IncomingResponse::Result))
}

use super::Catalog;
impl ToolScope {
    pub(in crate::agent) fn catalog(
        &mut self,
        trusted: bool,
        connector: &mut Option<BufReader<LocalStream>>,
        state: &Mutex<State>,
    ) -> Result<Catalog> {
        let http_servers = self
            .harness
            .as_ref()
            .filter(|_| self.socket.is_some() || !self.external.is_empty())
            .map_or(&[][..], |h| h.http_servers.as_slice());
        let mut external = Catalog::connect(
            &self.external,
            http_servers,
            std::path::Path::new(&self.cwd),
            state,
        )?;
        if trusted {
            let list = connector_request(
                self,
                connector,
                ("tools/list", &json!({}), Some(SETUP_REPLY_BOUND)),
                state,
            )?;
            external.register_editor(&list)?;
            external.discover_workspace(std::path::Path::new(&self.cwd), &mut self.update)?;
        } else if self.socket.is_some() {
            // A restricted workspace still reads files, so it keeps read-only built-ins such as
            // `ocr`; plugin and workspace MCP tools stay out.
            let list = connector_request(
                self,
                connector,
                ("tools/list", &json!({}), Some(SETUP_REPLY_BOUND)),
                state,
            )?;
            external.register_editor_offered(&list);
        }
        Ok(external)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::BufRead as _;
    use std::sync::Arc;

    #[test]
    fn a_silent_editor_fails_turn_setup_visibly_instead_of_stalling() {
        let scratch = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../../.octocode/tmp/tiny-direct-tests");
        std::fs::create_dir_all(&scratch).unwrap();
        let dir = tempfile::tempdir_in(scratch).unwrap();
        let socket = dir.path().join("silent-window");
        let listener = crate::LocalListener::bind_loopback_token(&socket).unwrap();
        let (release, held) = std::sync::mpsc::channel::<()>();
        let editor = std::thread::spawn(move || {
            let stream = listener.accept().unwrap();
            let mut line = String::new();
            BufReader::new(stream.try_clone().unwrap())
                .read_line(&mut line)
                .unwrap();
            assert!(line.contains("\"context\""));
            // Took the request and never answers, like a window that stopped drawing.
            let _ = held.recv();
            drop(stream);
        });
        let scope = ToolScope {
            client_name: "Tiny Agent".into(),
            selected_skill: None,
            harness: None,
            cwd: dir.path().to_string_lossy().into_owned(),
            socket: Some(socket),
            external: vec![],
            hot_mcp: std::collections::BTreeMap::new(),
            can_bash: false,
            permissions: Arc::default(),
            host_request: Box::new(|_, _, _| bail!("unused")),
            update: Box::new(|_| Ok(())),
        };
        let state = Mutex::new(State::default());
        let mut connector = None;
        let err = trusted_workspace(&scope, &mut connector, &state).unwrap_err();
        assert!(
            err.to_string().contains("did not answer `tools/call`"),
            "{err}"
        );
        assert!(connector.is_none(), "a timed-out connection is not reused");
        release.send(()).unwrap();
        editor.join().unwrap();
    }
}
