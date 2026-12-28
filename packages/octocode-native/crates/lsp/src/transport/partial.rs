//! Bounded collection of `partialResultToken` `$/progress` chunks, merged into
//! the final response in protocol order.

use octocode_engine::error::{Error, Result};
use serde_json::Value;
use std::collections::HashMap;
use std::sync::Mutex;

/// Cap on the retained partial-result bytes for one token.
const MAX_PARTIAL_RESULT_BYTES: usize = 16 * 1024 * 1024;

#[derive(Default)]
struct PartialResultBuffer {
    values: Vec<Value>,
    bytes: usize,
    overflowed: bool,
}

#[derive(Default)]
pub(super) struct PartialResultStore {
    buffers: Mutex<HashMap<String, PartialResultBuffer>>,
}

impl PartialResultStore {
    /// Starts collecting for `token`. The returned guard discards the buffer on
    /// drop, so a cancelled request never leaks up to 16 MiB of chunks.
    pub(super) fn begin(&self, token: String) -> PartialTokenGuard<'_> {
        {
            let mut buffers = self
                .buffers
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            buffers.insert(token.clone(), PartialResultBuffer::default());
        }
        PartialTokenGuard { store: self, token }
    }

    /// Records one chunk. Chunks for unknown (never begun or already finished)
    /// tokens are ignored; this is also how progress tokens are told apart.
    pub(super) fn record(&self, token: &str, value: Value) {
        let mut buffers = self
            .buffers
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let Some(buffer) = buffers.get_mut(token) else {
            return;
        };
        if buffer.overflowed {
            return;
        }
        let bytes = octocode_engine::json_size::bytes_or(&value, usize::MAX);
        if buffer.bytes.saturating_add(bytes) > MAX_PARTIAL_RESULT_BYTES {
            buffer.overflowed = true;
            buffer.values.clear();
            buffer.values.shrink_to_fit();
            return;
        }
        buffer.bytes += bytes;
        buffer.values.push(value);
    }

    /// `true` while `token` is an open partial-result token of ours.
    pub(super) fn is_tracking(&self, token: &str) -> bool {
        self.buffers
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .contains_key(token)
    }

    fn take(&self, token: &str) -> Option<PartialResultBuffer> {
        self.buffers
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .remove(token)
    }

    #[cfg(test)]
    pub(super) fn len(&self) -> usize {
        self.buffers.lock().map_or(0, |buffers| buffers.len())
    }
}

/// Owns one partial-result token for the lifetime of a request.
pub(super) struct PartialTokenGuard<'a> {
    store: &'a PartialResultStore,
    token: String,
}

impl PartialTokenGuard<'_> {
    #[cfg(test)]
    pub(super) fn token(&self) -> &str {
        &self.token
    }

    /// Merges the collected chunks (in arrival order) ahead of `final_result`.
    pub(super) fn finish(self, final_result: Value) -> Result<Value> {
        let buffer = self.store.take(&self.token).unwrap_or_default();
        if buffer.overflowed {
            return Err(Error::new(
                "LSP partial results exceeded the bounded collection limit",
            ));
        }
        let mut values = buffer.values;
        values.push(final_result);
        let mut iter = values.into_iter();
        let Some(first) = iter.next() else {
            return Ok(Value::Null);
        };
        Ok(iter.fold(first, merge_partial_result))
    }
}

impl Drop for PartialTokenGuard<'_> {
    fn drop(&mut self) {
        let _ = self.store.take(&self.token);
    }
}

fn merge_partial_result(earlier: Value, later: Value) -> Value {
    match (earlier, later) {
        (Value::Array(mut earlier), Value::Array(later)) => {
            earlier.extend(later);
            Value::Array(earlier)
        }
        (Value::Object(mut earlier), Value::Object(later)) => {
            for (key, later_value) in later {
                let merged = match earlier.remove(&key) {
                    Some(earlier_value) => merge_partial_result(earlier_value, later_value),
                    None => later_value,
                };
                earlier.insert(key, merged);
            }
            Value::Object(earlier)
        }
        (earlier, Value::Null) => earlier,
        (_, later) => later,
    }
}

#[cfg(test)]
mod tests;
