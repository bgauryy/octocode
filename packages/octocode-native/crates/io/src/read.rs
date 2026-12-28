//! The one bounded read of a stream, sync ([`read_limited`]) and async
//! ([`read_limited_async`], a child's pipe): at most `limit` bytes, and an
//! input that holds more is reported, never silently cut to a prefix.
//! (The HTTP body reader is [`retry::read_bounded`](crate::retry::read_bounded);
//! the engine, which depends on this crate, keeps its own cancellable source
//! read.)
use std::io::{self, Read};
use std::path::Path;
use tokio::io::{AsyncRead, AsyncReadExt};

/// Read at most `limit` bytes from `reader`; `Ok(None)` when it holds more.
/// The read stops one byte past `limit`, so an endless reader cannot grow
/// the buffer beyond it.
pub fn read_limited(reader: impl Read, limit: u64) -> io::Result<Option<Vec<u8>>> {
    read_limited_sized(reader, limit, 0)
}

/// [`read_limited`] of an input expected to hold about `expected` bytes (a
/// file's length): the buffer is allocated once at that size, plus the byte
/// that tells an input over `limit` apart, instead of regrowing while it
/// reads. The hint only sizes the buffer; `limit` alone bounds the read.
pub fn read_limited_sized(
    reader: impl Read,
    limit: u64,
    expected: u64,
) -> io::Result<Option<Vec<u8>>> {
    let capacity = usize::try_from(expected.min(limit).saturating_add(1)).unwrap_or(0);
    let mut bytes = Vec::with_capacity(if expected == 0 { 0 } else { capacity });
    reader
        .take(limit.saturating_add(1))
        .read_to_end(&mut bytes)?;
    Ok(within(bytes, limit))
}

/// Open the regular file at `path` and read at most `limit` bytes from it in a
/// single file-descriptor pass (no `stat`-then-`read` TOCTOU); returns
/// `Ok(None)` when it is not a regular file or holds more than `limit` bytes.
/// On Unix the descriptor opens with `O_NONBLOCK` first so a writerless FIFO or
/// device node never blocks in `open(2)` before `fstat` rejects it, then clears
/// `O_NONBLOCK` on regular files before reading.
pub fn read_file_limited(path: impl AsRef<Path>, limit: u64) -> io::Result<Option<Vec<u8>>> {
    #[cfg(unix)]
    let (file, expected) = {
        use std::os::fd::AsRawFd as _;
        use std::os::unix::fs::OpenOptionsExt as _;
        let file = std::fs::OpenOptions::new()
            .read(true)
            .custom_flags(libc::O_NONBLOCK)
            .open(path.as_ref())?;
        let meta = file.metadata()?;
        if !meta.is_file() {
            return Ok(None);
        }
        let fd = file.as_raw_fd();
        // SAFETY: `fd` is the live descriptor owned by `file`; `F_GETFL` reads
        // its open-file status flags without extra arguments.
        let flags = unsafe { libc::fcntl(fd, libc::F_GETFL) };
        if flags < 0 {
            return Err(io::Error::last_os_error());
        }
        // SAFETY: `fd` is the live descriptor owned by `file`, and clearing
        // `O_NONBLOCK` restores blocking reads on the regular file.
        if unsafe { libc::fcntl(fd, libc::F_SETFL, flags & !libc::O_NONBLOCK) } < 0 {
            return Err(io::Error::last_os_error());
        }
        (file, meta.len())
    };
    #[cfg(not(unix))]
    let (file, expected) = {
        let file = std::fs::File::open(path.as_ref())?;
        let meta = file.metadata()?;
        if !meta.is_file() {
            return Ok(None);
        }
        (file, meta.len())
    };
    read_limited_sized(file, limit, expected)
}

/// UTF-8 form of [`read_file_limited`]: returns `Err(InvalidData)` on invalid
/// UTF-8 and `Ok(None)` when the file exceeds `limit` or is not a regular file.
pub fn read_string_limited(path: impl AsRef<Path>, limit: u64) -> io::Result<Option<String>> {
    match read_file_limited(path, limit)? {
        Some(bytes) => String::from_utf8(bytes)
            .map(Some)
            .map_err(|err| io::Error::new(io::ErrorKind::InvalidData, err)),
        None => Ok(None),
    }
}

/// [`read_limited`] for an async reader.
pub async fn read_limited_async(
    reader: impl AsyncRead + Unpin,
    limit: u64,
) -> io::Result<Option<Vec<u8>>> {
    let mut bytes = Vec::new();
    reader
        .take(limit.saturating_add(1))
        .read_to_end(&mut bytes)
        .await?;
    Ok(within(bytes, limit))
}

fn within(bytes: Vec<u8>, limit: u64) -> Option<Vec<u8>> {
    (bytes.len() as u64 <= limit).then_some(bytes)
}

#[cfg(test)]
mod tests;
