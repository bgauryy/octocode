//! Only a pre-initialization rejection or quiet legacy peer may downgrade discovery.
use super::{State, client::Client};
use crate::mcp::{
    MODERN_VERSION, SUPPORTED_VERSIONS,
    version::{CAPS, INFO, VERSION},
};
use anyhow::{Context, Result, bail, ensure};
use serde_json::{Value, json};
use std::{
    sync::Mutex,
    time::{Duration, Instant},
};

pub(super) fn metadata() -> Value {
    json!({(VERSION):MODERN_VERSION,(CAPS):{},(INFO):identity()})
}
fn identity() -> Value {
    json!({"name":"tinyeditor","version":env!("CARGO_PKG_VERSION")})
}

pub(super) fn http_status(reply: &Value) -> Option<u64> {
    (reply["error"]["code"] == crate::mcp::version::HTTP_TRANSPORT_ERROR)
        .then(|| reply["error"]["data"]["httpStatus"].as_u64())
        .flatten()
}

impl Client {
    pub(super) fn negotiate(&mut self, state: &Mutex<State>) -> Result<Value> {
        self.negotiate_with_timeout(state, Duration::from_secs(if self.http { 15 } else { 3 }))
    }

    pub(super) fn negotiate_with_timeout(
        &mut self,
        state: &Mutex<State>,
        probe_timeout: Duration,
    ) -> Result<Value> {
        self.modern = true;
        match self.raw_request(
            "server/discover",
            json!({}),
            state,
            Some(Instant::now() + probe_timeout),
        ) {
            Ok(reply) if reply.get("result").is_some() => {
                let r = &reply["result"];
                ensure!(
                    r.get("resultType").is_none_or(|kind| kind == "complete")
                        && r["capabilities"].is_object(),
                    "Invalid modern MCP discovery result"
                );
                ensure!(
                    r["supportedVersions"]
                        .as_array()
                        .is_some_and(|v| v.iter().any(|v| v == MODERN_VERSION)),
                    "No common modern MCP protocol version"
                );
                return Ok(r.clone());
            }
            Ok(reply) => {
                let code = reply["error"]["code"]
                    .as_i64()
                    .context("Malformed MCP discovery error")?;
                ensure!(
                    reply["error"]["message"].is_string(),
                    "Malformed MCP discovery error"
                );
                if code == crate::mcp::version::HTTP_TRANSPORT_ERROR {
                    let status = reply["error"]["data"]["httpStatus"]
                        .as_u64()
                        .context("MCP transport failed")?;
                    bail!("MCP server returned HTTP {status}");
                }
                ensure!(
                    !(-32022..=-32020).contains(&code),
                    "Modern MCP discovery failed ({code})"
                );
            }
            Err(err)
                if !self.http
                    && err
                        .downcast_ref::<std::io::Error>()
                        .is_some_and(|e| e.kind() == std::io::ErrorKind::TimedOut) =>
            {
                // The reader of this child is still awaiting its discovery response.
                // Restart only the approved wrapper, before any tool call was admitted.
                super::binding::authorize(state)?;
                let replacement = Self::start(&self.spec, &self.cwd)?;
                *self = replacement;
            }
            Err(err) => return Err(err),
        }
        self.modern = false;
        let frame=self.raw_request("initialize",json!({"protocolVersion":SUPPORTED_VERSIONS[0],"capabilities":{},"clientInfo":identity()}),state,Some(Instant::now()+Duration::from_secs(15)))?;
        let result = frame
            .get("result")
            .context("MCP initialization was refused")?;
        ensure!(
            result["capabilities"].is_object()
                && result["protocolVersion"]
                    .as_str()
                    .is_some_and(|v| SUPPORTED_VERSIONS.contains(&v)),
            "Unsupported legacy MCP protocol"
        );
        self.notify("notifications/initialized", state)?;
        Ok(result.clone())
    }
}
