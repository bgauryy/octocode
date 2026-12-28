//! On macOS rust-analyzer handles range highlighting on a latency-sensitive
//! worker. Queue the point range first so it can populate shared queries
//! before the ordinary hover starts. With parallel workers the hover can win
//! a dependency midway through inference and stall both requests under load.

use super::LspLanguageServerConfig;
use serde_json::{Value, json};
use std::sync::Mutex;

pub(super) const RANGE: &str = "textDocument/semanticTokens/range";

pub(super) struct RustStart {
    pending: Mutex<bool>,
}

impl RustStart {
    pub(super) fn configure(config: &mut LspLanguageServerConfig, busy: bool) -> Option<Self> {
        // A burst of simultaneous starts can precede the first rise in
        // load average. Apply both scheduling choices at foreground launch.
        if (!busy && !cfg!(target_os = "macos"))
            || config.language_id.as_deref() != Some("rust")
            || !crate::config::is_rust_analyzer_command(&config.command)
        {
            return None;
        }
        let options = config.initialization_options.as_mut()?.as_object_mut()?;
        // An explicit policy, including just a worker count, belongs to the user.
        if options.contains_key("cachePriming") {
            return None;
        }
        options.insert("cachePriming".into(), json!({"enable": false}));
        options.entry("numThreads").or_insert_with(|| json!(1));
        Some(Self {
            pending: Mutex::new(false),
        })
    }

    pub(super) fn negotiated(&self, result: &Value) {
        let supported = result
            .pointer("/capabilities/semanticTokensProvider/range")
            .is_some_and(|range| range == true || range.is_object());
        *self
            .pending
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = supported;
    }

    /// Claim and enqueue as one operation. A competing hover cannot pass
    /// the first hint while its caller is descheduled. The enqueue is
    /// nonblocking, and no guard is held while waiting for a reply.
    pub(super) fn queue<T>(
        &self,
        method: &str,
        params: &Value,
        enqueue: impl FnOnce(Value) -> Option<T>,
    ) -> Option<T> {
        let mut pending = self
            .pending
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if !*pending {
            return None;
        }
        let document = params.get("textDocument")?;
        let point = match params.get("position") {
            Some(position) => position.clone(),
            None if method == "textDocument/diagnostic" => json!({"line":0, "character":0}),
            None => return None,
        };
        *pending = false;
        enqueue(json!({"textDocument":document,"range":{"start":point,"end":point}}))
    }
}
