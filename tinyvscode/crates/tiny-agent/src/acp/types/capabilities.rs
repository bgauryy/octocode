//! What a child agent advertises during `initialize`.
use serde_json::Value;

/// Capabilities reported by the child agent during `initialize`.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "independent ACP v1 capability flags advertised by the agent"
)]
pub struct AcpCapabilities {
    pub agent_name: String,
    pub agent_version: Option<String>,
    pub can_load_session: bool,
    pub can_list_sessions: bool,
    pub can_compact_session: bool,
    pub can_manage_permissions: bool,
    /// The agent takes `_tinyeditor/steer` messages during a running turn.
    pub can_steer: bool,
    /// The agent stops one worker of a running swarm (`_tinyeditor/swarm/stop`).
    pub can_stop_swarm_worker: bool,
    /// The agent skips a pending provider retry wait (`_tinyeditor/retry/now`).
    pub can_retry_now: bool,
    /// The agent searches all chats of the workspace (`_tinyeditor/session/search`).
    pub can_search_sessions: bool,
    /// The agent stores chat titles (`_tinyeditor/session/rename`).
    pub can_rename_sessions: bool,
    /// Provider-owned authentication methods (wire ID and display name).
    pub auth_methods: Vec<(String, String)>,
}

/// Summary of an earlier session returned by `session/list`.
pub(in crate::acp) fn parse_capabilities(result: &Value) -> AcpCapabilities {
    let info = result.get("agentInfo");
    let agent_name = info
        .and_then(|v| v.get("name"))
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
        .unwrap_or("acp-agent")
        .to_owned();
    let agent_version = info
        .and_then(|v| v.get("version"))
        .and_then(Value::as_str)
        .map(str::to_owned);
    let caps = result.get("agentCapabilities");
    let can_load_session = caps
        .and_then(|c| c.get("loadSession"))
        .or_else(|| result.get("loadSession"))
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let can_list_sessions = caps
        .and_then(|c| c.get("sessionCapabilities"))
        .or_else(|| result.get("sessionCapabilities"))
        .and_then(|s| s.get("list"))
        .is_some_and(|v| !v.is_null() && v != &Value::Bool(false));
    AcpCapabilities {
        agent_name,
        agent_version,
        can_load_session,
        can_list_sessions,
        can_compact_session: caps.is_some_and(|c| c["_meta"]["tinyeditor/sessionCompact"] == true),
        can_manage_permissions: caps
            .is_some_and(|c| c["_meta"]["tinyeditor/sessionPermissions"] == true),
        can_steer: caps.is_some_and(|c| c["_meta"]["tinyeditor/sessionSteer"] == true),
        can_stop_swarm_worker: caps.is_some_and(|c| c["_meta"]["tinyeditor/swarmStop"] == true),
        can_retry_now: caps.is_some_and(|c| c["_meta"]["tinyeditor/retryNow"] == true),
        can_search_sessions: caps.is_some_and(|c| c["_meta"]["tinyeditor/sessionSearch"] == true),
        can_rename_sessions: caps.is_some_and(|c| c["_meta"]["tinyeditor/sessionRename"] == true),
        auth_methods: result["authMethods"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|method| {
                let id = method["id"].as_str().filter(|id| !id.is_empty())?;
                Some((
                    id.to_owned(),
                    method["name"].as_str().unwrap_or(id).to_owned(),
                ))
            })
            .collect(),
    }
}
