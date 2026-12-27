//! The warm server on Unix sockets; see the parent module for its promises.

pub(super) mod client;
pub(super) mod daemon;
mod frames;
mod identity;
mod sandbox;
pub(super) mod sockets;
mod startup;
mod surface;
#[cfg(test)]
mod tests;

pub(super) use super::pool::same_dir_form;

/// Largest request line a client may send; longer lines are refused unbuffered.
pub(super) const MAX_REQUEST_BYTES: u64 = 16 * 1024 * 1024;

/// Read one request line of at most `limit` bytes from `reader`, leaving the
/// rest buffered; `None` at end of stream, on error, or when the line is longer
/// than the limit.
pub(super) async fn read_line_bounded<R>(reader: &mut R, limit: u64) -> Option<String>
where
    R: tokio::io::AsyncBufRead + Unpin,
{
    use tokio::io::{AsyncBufReadExt, AsyncReadExt};
    let mut bounded = (&mut *reader).take(limit + 1);
    let mut line = String::new();
    let read = bounded.read_line(&mut line).await.ok()?;
    (read > 0 && read as u64 <= limit).then_some(line)
}
