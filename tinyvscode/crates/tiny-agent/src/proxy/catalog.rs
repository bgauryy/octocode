//! Ask the same workspace endpoint that would receive a tool call for its current catalog.
use std::io::{self, BufReader, Write};

use serde_json::Value;

use super::{Proxy, connect_local};
use crate::local_ipc::{CONNECT_TIMEOUT, LocalStream};
use crate::rpc::{self, Incoming, RpcError};

impl Proxy {
    pub(super) fn live_catalog(&self, request: &Incoming, line: &str) -> Option<Value> {
        let Incoming::Request { id, method, .. } = request else {
            return None;
        };
        if method != "tools/list" {
            return None;
        }
        for path in self.targets().ok()? {
            let result = match connect_local(&path) {
                Ok(stream) => request_catalog(stream, id, line),
                Err(error)
                    if matches!(
                        error.kind(),
                        io::ErrorKind::ConnectionRefused | io::ErrorKind::NotFound
                    ) =>
                {
                    continue;
                }
                Err(error) => Err(error),
            };
            return Some(result.unwrap_or_else(|error| {
                rpc::error_response(
                    id.clone(),
                    &RpcError::new(-32000, format!("Could not list workspace tools: {error}")),
                )
            }));
        }
        None
    }
}

fn request_catalog(mut stream: LocalStream, id: &Value, line: &str) -> io::Result<Value> {
    stream.set_read_timeout(Some(CONNECT_TIMEOUT))?;
    stream.set_write_timeout(Some(CONNECT_TIMEOUT))?;
    writeln!(stream, "{line}")?;
    let Some(reply) = rpc::read_line(&mut BufReader::new(stream))? else {
        return Err(io::Error::from(io::ErrorKind::UnexpectedEof));
    };
    match rpc::parse(&reply) {
        Incoming::Response(reply) if &reply["id"] == id => Ok(reply),
        _ => Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "Invalid workspace tool catalog reply",
        )),
    }
}
