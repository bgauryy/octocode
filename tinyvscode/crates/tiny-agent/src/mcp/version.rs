//! Protocol revision checks shared by the MCP server and outbound client.
use super::{MODERN_VERSION, SUPPORTED_VERSIONS};
use crate::rpc::{self, RpcError};
use crate::window::ClientInfo;
use serde_json::{Map, Value, json};

/// Tinyeditor's local HTTP-to-stdio bridge reports transport failures outside reserved RPC codes.
pub const HTTP_TRANSPORT_ERROR: i64 = 1001;

pub const VERSION: &str = "io.modelcontextprotocol/protocolVersion";
pub const CAPS: &str = "io.modelcontextprotocol/clientCapabilities";
pub const INFO: &str = "io.modelcontextprotocol/clientInfo";

pub fn mode(id: &Value, method: &str, params: &Map<String, Value>) -> Result<bool, Value> {
    let meta = params.get("_meta");
    let modern = method == "server/discover"
        || meta.is_some_and(|m| {
            m.get(VERSION).is_some() || m.get(CAPS).is_some() || m.get(INFO).is_some()
        });
    if modern {
        let version = meta.and_then(|m| m[VERSION].as_str());
        if let Some(version) = version
            && version != MODERN_VERSION
        {
            return Err(json!({"jsonrpc":"2.0","id":id,"error":{
                "code":-32022,"message":"Unsupported protocol version",
                "data":{"supported":versions(),"requested":version}
            }}));
        }
        if version.is_none() || !meta.is_some_and(|m| m[CAPS].is_object()) {
            return Err(rpc::error_response(
                id.clone(),
                &RpcError::invalid_params(
                    "Modern requests require protocolVersion and clientCapabilities in _meta",
                ),
            ));
        }
        if let Some(info) = meta.and_then(|m| m.get(INFO))
            && (ClientInfo::from_value(info).is_none() || !info["version"].is_string())
        {
            return Err(rpc::error_response(
                id.clone(),
                &RpcError::invalid_params("Invalid clientInfo"),
            ));
        }
    }
    Ok(modern)
}

pub(crate) fn versions() -> Vec<&'static str> {
    std::iter::once(MODERN_VERSION)
        .chain(SUPPORTED_VERSIONS)
        .collect()
}

/// A 16 MiB skill resource may expand sixfold under JSON control-character escaping.
pub const SKILL_RESOURCE_FRAME_BYTES: usize = 6 * (16 << 20) + (64 << 10);
