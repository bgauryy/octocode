//! One MCP wire format, shared by the in-process and warm servers.
use octocode_native::runtime::RuntimeError;
use octocode_native::runtime::error::{McpResult, mcp_result};
use octocode_runtime_base::response::outcome::ToolOutcome;
use serde_json::Value;

/// Project only a completed, sanitized success. Rejections and protocol
/// failures retain their normal JSON error handling.
pub(in crate::cli) fn reply(
    tool: &str,
    mut result: Result<ToolOutcome, RuntimeError>,
    query: &Value,
) -> Result<McpResult, RuntimeError> {
    if let Ok(outcome) = &mut result
        && outcome.failure.is_none()
        && !outcome.is_error()
    {
        crate::cli::lean::project(
            tool,
            query,
            outcome.continued.as_ref(),
            &mut outcome.structured_content,
        );
    }
    mcp_result(tool, result)
}

/// Run `render` (a finished call's reply: its serialization or text view)
/// on the blocking pool, not the reactor: a reply as large as a whole file
/// would otherwise hold every other connection's frames and progress for as
/// long as it renders. A panic while rendering unwinds into the caller, as
/// it did on the reactor; `None` when the runtime is shutting down.
pub(in crate::cli) async fn off_reactor<T: Send + 'static>(
    render: impl FnOnce() -> T + Send + 'static,
) -> Option<T> {
    match tokio::task::spawn_blocking(render).await {
        Ok(rendered) => Some(rendered),
        Err(error) => match error.try_into_panic() {
            Ok(payload) => std::panic::resume_unwind(payload),
            Err(_) => None,
        },
    }
}

#[cfg(test)]
mod tests;
