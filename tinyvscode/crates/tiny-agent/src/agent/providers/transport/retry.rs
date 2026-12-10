//! Provider retries the client can see (`_tinyeditor/retry`) and cut short (`retry/now`).
use std::sync::Mutex;

use super::State;
use super::http::HttpStatus;

/// The first request plus four retries of a rate-limited, overloaded or unreachable provider:
/// waits of 1, 2, 4 and 8 seconds unless the provider names its own.
pub(super) const MAX_ATTEMPTS: u32 = 5;

/// How long to wait before `attempt` (2 for the first retry), or `None` when this failure is
/// not worth repeating. The provider's `x-should-retry` decides first; otherwise network
/// failures, timeouts, conflicts, rate limits and server errors are retried, except a spent
/// balance or quota, which fails the same way every time. A provider's own wait
/// (`Retry-After`) is kept whole: waiting less only earns another refusal.
pub(super) fn wait_ms(status: &HttpStatus, attempt: u32) -> Option<u64> {
    let retryable = status.should_retry.unwrap_or({
        !status.out_of_credit
            && matches!(
                status.status,
                0 | 408 | 409 | 429 | 500 | 502 | 503 | 504 | 529
            )
    });
    let backoff = 1_000_u64 << attempt.saturating_sub(2).min(6);
    retryable.then(|| status.retry_after_ms.unwrap_or(backoff))
}

/// Waits out a retry backoff, ending early when the client asks to retry now
/// (`_tinyeditor/retry/now`); `false` when the turn was cancelled meanwhile.
pub(super) fn wait_for_retry(shared: &Mutex<State>, wait_ms: u64) -> bool {
    const STEP: std::time::Duration = std::time::Duration::from_millis(20);
    let deadline = std::time::Instant::now() + std::time::Duration::from_millis(wait_ms);
    shared.lock().expect("turn state mutex").retry.pending = true;
    let proceed = loop {
        {
            let mut state = shared.lock().expect("turn state mutex");
            if state.cancelled {
                break false;
            }
            if std::mem::take(&mut state.retry.now) {
                break true;
            }
        }
        let Some(left) = deadline.checked_duration_since(std::time::Instant::now()) else {
            break true;
        };
        std::thread::sleep(left.min(STEP));
    };
    let mut state = shared.lock().expect("turn state mutex");
    state.retry.pending = false;
    state.retry.now = false;
    proceed
}

/// Tells the client a retry is coming; `false` when the turn was cancelled instead.
pub(super) fn announce_retry(
    shared: &Mutex<State>,
    attempt: u32,
    wait_ms: u64,
    reason: &str,
) -> bool {
    let notice = {
        let state = shared.lock().expect("turn state mutex");
        if state.cancelled {
            return false;
        }
        state.notice.clone()
    };
    if let Some(notice) = notice {
        let _ = notice(serde_json::json!({
            "sessionUpdate": crate::acp::RETRY_UPDATE, "attempt": attempt,
            "maxAttempts": MAX_ATTEMPTS, "retryInMs": wait_ms, "reason": reason,
        }));
    }
    true
}

pub(super) const fn retry_reason(status: u16) -> &'static str {
    match status {
        0 => "network",
        429 => "rate_limited",
        408 => "timeout",
        529 => "overloaded",
        _ => "server_error",
    }
}
