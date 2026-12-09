use super::{
    BufReader, Context, LocalStream, Mutex, Result, State, ToolCall, ToolScope, Value, bail,
    ensure, ensure_active, json, rpc,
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
    let response = connector_call(
        scope,
        connector,
        &ToolCall {
            id: "workspace-context",
            name: "context",
            args: json!({}),
        },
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
    connector_request(scope, connector, "tools/call", &params, state)
}

fn connector_request(
    scope: &ToolScope,
    connector: &mut Option<BufReader<LocalStream>>,
    method: &str,
    params: &Value,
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
        rpc::write_message(reader.get_mut(), &request)
            .context("Could not send the workspace tool call")?;
        let line = rpc::read_line(reader)?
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
            let list = connector_request(self, connector, "tools/list", &json!({}), state)?;
            external.register_editor(&list)?;
            external.discover_workspace(std::path::Path::new(&self.cwd), &mut self.update)?;
        }
        Ok(external)
    }
}
