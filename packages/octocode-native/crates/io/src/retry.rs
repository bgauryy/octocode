//! The one retry owner every HTTP client shares (GitHub, artifact
//! registries, classification): response headers, the provider-requested
//! delay, jittered [`Backoff`], [`classify_status`], and the bounded body
//! reader [`read_bounded`]. Each client keeps its own constants and policy.
use crate::budget::BudgetStop;
#[cfg(feature = "http")]
use crate::budget::RequestBudget;
#[cfg(feature = "http")]
use crate::http::parse_http_date;
#[cfg(feature = "http")]
use bytes::{Bytes, BytesMut};
#[cfg(feature = "http")]
use flate2::write::MultiGzDecoder;
#[cfg(feature = "http")]
use futures_util::StreamExt;
#[cfg(feature = "http")]
use reqwest::header::{CONTENT_ENCODING, HeaderMap, RETRY_AFTER};
#[cfg(feature = "http")]
use std::io::Write;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

/// Full-jitter exponential backoff: uniform in `[0, base * 2^attempt]`,
/// bounded by `cap`, never below `floor` (so `Retry-After: 0` cannot
/// hot-loop where a floor is set).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Backoff {
    pub base: Duration,
    pub cap: Duration,
    pub floor: Duration,
}

impl Backoff {
    /// The jittered wait before retry `attempt` (0-based).
    pub fn next_delay(&self, attempt: u32) -> Duration {
        full_jitter(self.base, attempt, self.cap).max(self.floor)
    }

    /// The provider's requested delay (floored), else [`Self::next_delay`].
    pub fn after(&self, requested: Option<Duration>, attempt: u32) -> Duration {
        requested.map_or_else(|| self.next_delay(attempt), |delay| delay.max(self.floor))
    }
}

/// What an HTTP status says about retrying. The classification and its
/// retry verdict ([`StatusClass::is_retryable`]) are shared; each client
/// only bounds how often it retries.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum StatusClass {
    /// 2xx.
    Success,
    /// 3xx.
    Redirect,
    /// 429: the client is over its rate.
    RateLimited,
    /// 503 or 529: the provider sheds load.
    Overloaded,
    /// 408: the provider timed the request out.
    Timeout,
    /// 500, 502, 504: a transient server failure.
    Transient,
    /// Any other 5xx (501, 505, ...).
    ServerFault,
    /// Any other status.
    Final,
}

impl StatusClass {
    /// Any 5xx class.
    pub fn is_server(self) -> bool {
        matches!(self, Self::Overloaded | Self::Transient | Self::ServerFault)
    }

    /// Worth another attempt: a rate limit, a provider timeout (408) or any
    /// 5xx. Every client shares this verdict; each still bounds how often
    /// it retries.
    pub fn is_retryable(self) -> bool {
        self.is_server() || matches!(self, Self::RateLimited | Self::Timeout)
    }
}

pub fn classify_status(status: u16) -> StatusClass {
    match status {
        200..=299 => StatusClass::Success,
        300..=399 => StatusClass::Redirect,
        429 => StatusClass::RateLimited,
        503 | 529 => StatusClass::Overloaded,
        408 => StatusClass::Timeout,
        500 | 502 | 504 => StatusClass::Transient,
        500..=599 => StatusClass::ServerFault,
        _ => StatusClass::Final,
    }
}

/// A send failure worth another attempt: the connection could not be
/// opened, timed out, or failed while the request was in flight.
#[cfg(feature = "http")]
pub fn is_retryable_send(error: &reqwest::Error) -> bool {
    error.is_connect() || error.is_timeout() || error.is_request()
}

/// Why a bounded body read stopped short.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum BodyError {
    /// The request budget stopped the read.
    Stopped(BudgetStop),
    /// The body exceeded the limit.
    TooLarge,
    /// The connection failed mid-body.
    Transport,
    /// The body arrived and does not decode as its `Content-Encoding` says:
    /// asking again gets the same bytes.
    Decode,
}

/// Whether the response declares gzip content encoding (`gzip` or `x-gzip`,
/// case-insensitive, trimmed).
#[cfg(feature = "http")]
fn is_gzip_encoded(headers: &HeaderMap) -> bool {
    headers.get_all(CONTENT_ENCODING).iter().any(|value| {
        value.to_str().ok().is_some_and(|text| {
            text.split(',').any(|token| {
                let token = token.trim();
                token.eq_ignore_ascii_case("gzip") || token.eq_ignore_ascii_case("x-gzip")
            })
        })
    })
}

/// Sink for streaming gzip decompression that refuses to grow past `limit`
/// bytes, aborting inflation as soon as decoded output exceeds the bound.
#[cfg(feature = "http")]
struct BoundedVecWriter {
    buf: Vec<u8>,
    limit: usize,
    exceeded: bool,
}

#[cfg(feature = "http")]
impl BoundedVecWriter {
    fn with_capacity(capacity: usize, limit: usize) -> Self {
        Self {
            buf: Vec::with_capacity(capacity.min(limit)),
            limit,
            exceeded: false,
        }
    }
}

#[cfg(feature = "http")]
impl Write for BoundedVecWriter {
    fn write(&mut self, data: &[u8]) -> std::io::Result<usize> {
        if self.exceeded || self.buf.len().saturating_add(data.len()) > self.limit {
            self.exceeded = true;
            return Err(std::io::Error::other("body exceeded limit"));
        }
        self.buf.extend_from_slice(data);
        Ok(data.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

/// A response body read within `budget` and at most `limit` bytes. A body
/// that stalls after its headers is bounded by the request deadline too.
/// A declared uncompressed length is read into one buffer of that size, and a
/// declared length over `limit` is refused before the body is read. Gzipped
/// bodies (`Content-Encoding: gzip` / `x-gzip`) are decompressed in a
/// streaming fashion bounded by decoded `limit`.
#[cfg(feature = "http")]
pub async fn read_bounded(
    response: reqwest::Response,
    budget: &RequestBudget,
    limit: usize,
) -> Result<Bytes, BodyError> {
    if is_gzip_encoded(response.headers()) {
        return read_bounded_gzip(response, budget, limit).await;
    }
    let mut body = BytesMut::with_capacity(declared_capacity(response.content_length(), limit)?);
    let mut stream = response.bytes_stream();
    while let Some(chunk) = budget
        .wait_stalled(stream.next())
        .await
        .map_err(BodyError::Stopped)?
    {
        let chunk = chunk.map_err(|_| BodyError::Transport)?;
        if body.len().saturating_add(chunk.len()) > limit {
            return Err(BodyError::TooLarge);
        }
        body.extend_from_slice(&chunk);
    }
    Ok(body.freeze())
}

#[cfg(feature = "http")]
async fn read_bounded_gzip(
    response: reqwest::Response,
    budget: &RequestBudget,
    limit: usize,
) -> Result<Bytes, BodyError> {
    let initial_capacity = response
        .content_length()
        .and_then(|declared| usize::try_from(declared).ok())
        .unwrap_or(0)
        .min(limit);
    let mut decoder = MultiGzDecoder::new(BoundedVecWriter::with_capacity(initial_capacity, limit));
    let mut stream = response.bytes_stream();
    let mut received_any = false;
    while let Some(chunk) = budget
        .wait_stalled(stream.next())
        .await
        .map_err(BodyError::Stopped)?
    {
        let chunk = chunk.map_err(|_| BodyError::Transport)?;
        if chunk.is_empty() {
            continue;
        }
        received_any = true;
        if decoder.write_all(&chunk).is_err() {
            return Err(if decoder.get_ref().exceeded {
                BodyError::TooLarge
            } else {
                BodyError::Decode
            });
        }
    }
    if !received_any {
        return Ok(Bytes::new());
    }
    if decoder.try_finish().is_err() {
        return Err(if decoder.get_ref().exceeded {
            BodyError::TooLarge
        } else {
            BodyError::Decode
        });
    }
    let writer = decoder.finish().map_err(|_| BodyError::Decode)?;
    Ok(Bytes::from(writer.buf))
}

/// Sink adapter for streaming gzip decompression that enforces a decoded byte
/// bound and stops inflation immediately when `sink` returns `Break`.
#[cfg(feature = "http")]
struct BoundedSinkWriter<F> {
    sink: F,
    written: usize,
    limit: usize,
    stop: Option<Result<(), BodyError>>,
}

#[cfg(feature = "http")]
impl<F> BoundedSinkWriter<F> {
    fn new(sink: F, limit: usize) -> Self {
        Self {
            sink,
            written: 0,
            limit,
            stop: None,
        }
    }
}

#[cfg(feature = "http")]
impl<F: FnMut(&[u8]) -> std::ops::ControlFlow<()>> Write for BoundedSinkWriter<F> {
    fn write(&mut self, data: &[u8]) -> std::io::Result<usize> {
        if self.stop.is_some() {
            return Err(std::io::Error::other("sink stopped"));
        }
        if data.is_empty() {
            return Ok(0);
        }
        let next = self.written.saturating_add(data.len());
        if next > self.limit {
            self.stop = Some(Err(BodyError::TooLarge));
            return Err(std::io::Error::other("body exceeded limit"));
        }
        self.written = next;
        if (self.sink)(data).is_break() {
            self.stop = Some(Ok(()));
            return Err(std::io::Error::other("sink stopped early"));
        }
        Ok(data.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

/// Stream a response body into `sink` within `budget` and at most `limit`
/// delivered/decoded bytes. Does not reject `Content-Length > limit` up front:
/// `sink` may return [`std::ops::ControlFlow::Break`] after inspecting only
/// the prefix it needs. Gzipped bodies (`Content-Encoding: gzip` / `x-gzip`)
/// are decompressed incrementally before delivery.
#[cfg(feature = "http")]
pub async fn read_bounded_chunks(
    response: reqwest::Response,
    budget: &RequestBudget,
    limit: usize,
    mut sink: impl FnMut(&[u8]) -> std::ops::ControlFlow<()>,
) -> Result<(), BodyError> {
    if is_gzip_encoded(response.headers()) {
        return read_bounded_chunks_gzip(response, budget, limit, sink).await;
    }
    let mut stream = response.bytes_stream();
    let mut read = 0usize;
    while let Some(chunk) = budget
        .wait_stalled(stream.next())
        .await
        .map_err(BodyError::Stopped)?
    {
        let chunk = chunk.map_err(|_| BodyError::Transport)?;
        if chunk.is_empty() {
            continue;
        }
        read = read.saturating_add(chunk.len());
        if read > limit {
            return Err(BodyError::TooLarge);
        }
        if sink(&chunk).is_break() {
            return Ok(());
        }
    }
    Ok(())
}

#[cfg(feature = "http")]
async fn read_bounded_chunks_gzip(
    response: reqwest::Response,
    budget: &RequestBudget,
    limit: usize,
    sink: impl FnMut(&[u8]) -> std::ops::ControlFlow<()>,
) -> Result<(), BodyError> {
    let mut decoder = MultiGzDecoder::new(BoundedSinkWriter::new(sink, limit));
    let mut stream = response.bytes_stream();
    let mut received_any = false;
    while let Some(chunk) = budget
        .wait_stalled(stream.next())
        .await
        .map_err(BodyError::Stopped)?
    {
        let chunk = chunk.map_err(|_| BodyError::Transport)?;
        if chunk.is_empty() {
            continue;
        }
        received_any = true;
        if decoder.write_all(&chunk).is_err() {
            return decoder.get_ref().stop.unwrap_or(Err(BodyError::Decode));
        }
    }
    if !received_any {
        return Ok(());
    }
    if decoder.try_finish().is_err() {
        return decoder.get_ref().stop.unwrap_or(Err(BodyError::Decode));
    }
    decoder.finish().map_err(|_| BodyError::Decode)?;
    Ok(())
}

/// The buffer a body of `declared` bytes needs, `0` when its length is not
/// declared (a chunked or decompressed body grows as it arrives); a declared
/// length over `limit` is [`BodyError::TooLarge`] at once, as reading it
/// would end. The transport holds a body to its declared length, so a
/// buffer of that size is never outgrown.
#[cfg(feature = "http")]
fn declared_capacity(declared: Option<u64>, limit: usize) -> Result<usize, BodyError> {
    match declared.map(usize::try_from) {
        None => Ok(0),
        Some(Ok(length)) if length <= limit => Ok(length),
        Some(_) => Err(BodyError::TooLarge),
    }
}

/// A header's non-negative integer value, surrounding whitespace ignored.
#[cfg(feature = "http")]
pub fn header_u64(headers: &HeaderMap, name: &str) -> Option<u64> {
    headers.get(name)?.to_str().ok()?.trim().parse().ok()
}

#[cfg(feature = "http")]
fn header_seconds(headers: &HeaderMap, name: &str) -> Option<f64> {
    headers
        .get(name)?
        .to_str()
        .ok()?
        .trim()
        .parse::<f64>()
        .ok()
        .filter(|value| value.is_finite() && *value >= 0.0)
}

/// Provider-requested delay: `retry-after-ms`, then `Retry-After` as
/// delta-seconds or an RFC 9110 HTTP-date (relative to `now`), each bounded
/// by `max`.
#[cfg(feature = "http")]
#[cfg_attr(
    octocode_clippy_ratchet,
    expect(
        clippy::disallowed_methods,
        reason = "Converts server-provided Retry-After values; these are not fixed work limits"
    )
)]
pub fn retry_after_delay(headers: &HeaderMap, max: Duration, now: SystemTime) -> Option<Duration> {
    if let Some(milliseconds) = header_u64(headers, "retry-after-ms") {
        return Some(Duration::from_millis(milliseconds).min(max));
    }
    if let Some(milliseconds) = header_seconds(headers, "retry-after-ms") {
        return Some(
            Duration::try_from_secs_f64(milliseconds / 1000.0)
                .unwrap_or(Duration::MAX)
                .min(max),
        );
    }
    if let Some(seconds) = header_u64(headers, RETRY_AFTER.as_str()) {
        return Some(Duration::from_secs(seconds).min(max));
    }
    if let Some(seconds) = header_seconds(headers, RETRY_AFTER.as_str()) {
        return Some(
            Duration::try_from_secs_f64(seconds)
                .unwrap_or(Duration::MAX)
                .min(max),
        );
    }
    let date = parse_http_date(headers.get(RETRY_AFTER)?.to_str().ok()?, now)?;
    Some(date.duration_since(now).unwrap_or(Duration::ZERO).min(max))
}

/// Full-jitter exponential backoff: uniform in `[0, base * 2^attempt]`,
/// bounded by `cap`.
fn full_jitter(base: Duration, attempt: u32, cap: Duration) -> Duration {
    let ceiling = u64::try_from(
        base.saturating_mul(1_u32 << attempt.min(16))
            .min(cap)
            .as_millis(),
    )
    .unwrap_or(u64::MAX);
    if ceiling == 0 {
        return Duration::ZERO;
    }
    let mut bytes = [0_u8; 8];
    let random = if getrandom::fill(&mut bytes).is_ok() {
        u64::from_le_bytes(bytes)
    } else {
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|value| value.subsec_nanos() as u64)
            .unwrap_or(0)
    };
    // When the inclusive range covers every u64, the random word already
    // samples it: its length cannot be represented by ceiling + 1.
    let millis = ceiling
        .checked_add(1)
        .map_or(random, |width| random % width);
    #[cfg_attr(
        octocode_clippy_ratchet,
        expect(
            clippy::disallowed_methods,
            reason = "Samples jittered retry backoff within caller-supplied cap, not a fixed work limit"
        )
    )]
    Duration::from_millis(millis)
}

#[cfg(test)]
mod tests;
