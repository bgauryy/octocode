//! Content identity: the canonical lowercase-hex SHA-256 digest (64 chars)
//! that graph identities and cache keys are built from.
use serde_json::Value;
use sha2::{Digest, Sha256};

mod listed;

pub use listed::ListedFiles;
pub use listed::stamp_of;

pub fn sha256(bytes: &[u8]) -> String {
    #[cfg(any(test, feature = "test-hooks"))]
    HASHED_BYTES.with(|hashed| hashed.set(hashed.get() + bytes.len()));
    hex::encode(Sha256::digest(bytes))
}

#[cfg(any(test, feature = "test-hooks"))]
thread_local! {
    static HASHED_BYTES: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// Bytes [`sha256`] hashed on this thread so far: a test reads it before and
/// after a call to count what the call hashed.
#[cfg(any(test, feature = "test-hooks"))]
#[must_use]
pub fn hashed_bytes() -> usize {
    HASHED_BYTES.with(std::cell::Cell::get)
}

/// The raw SHA-256 of `bytes`.
#[must_use]
pub fn sha256_digest(bytes: &[u8]) -> [u8; 32] {
    #[cfg(any(test, feature = "test-hooks"))]
    HASHED_BYTES.with(|hashed| hashed.set(hashed.get() + bytes.len()));
    Sha256::digest(bytes).into()
}

/// The SHA-256 of one read's bytes, hashed on first use and kept: the
/// readers of one read of a file (a search's judge and the index record of
/// its bytes) hash them once, and none when none needs the digest. A text
/// decoded in place is the read itself or the read less its last byte (a
/// search joins away a final line break): one pass gives both digests.
pub struct LazyDigest<'a> {
    bytes: &'a [u8],
    /// The digest of the whole read, then of all but its last byte.
    digests: std::cell::OnceCell<([u8; 32], [u8; 32])>,
}

impl<'a> LazyDigest<'a> {
    #[must_use]
    pub fn new(bytes: &'a [u8]) -> Self {
        Self {
            bytes,
            digests: std::cell::OnceCell::new(),
        }
    }

    /// The bytes this digest is of.
    #[must_use]
    pub fn bytes(&self) -> &'a [u8] {
        self.bytes
    }

    /// The SHA-256 of [`Self::bytes`].
    #[must_use]
    pub fn get(&self) -> [u8; 32] {
        self.digests().0
    }

    /// The SHA-256 of [`Self::bytes`] if already computed, without hashing now.
    #[must_use]
    pub fn cached(&self) -> Option<[u8; 32]> {
        self.digests.get().map(|digests| digests.0)
    }

    /// The SHA-256 of `text` when it is these very bytes, or all of them but
    /// the last (the same memory, not an equal copy); `None` for any other.
    #[must_use]
    pub fn of(&self, text: &[u8]) -> Option<[u8; 32]> {
        if !std::ptr::eq(text.as_ptr(), self.bytes.as_ptr()) {
            return None;
        }
        if text.len() == self.bytes.len() {
            Some(self.digests().0)
        } else if text.len().checked_add(1) == Some(self.bytes.len()) {
            Some(self.digests().1)
        } else {
            None
        }
    }

    fn digests(&self) -> &([u8; 32], [u8; 32]) {
        self.digests.get_or_init(|| {
            #[cfg(any(test, feature = "test-hooks"))]
            HASHED_BYTES.with(|hashed| hashed.set(hashed.get() + self.bytes.len()));
            let (head, last) = self.bytes.split_at(self.bytes.len().saturating_sub(1));
            let mut hasher = Sha256::new();
            hasher.update(head);
            let shorter: [u8; 32] = hasher.clone().finalize().into();
            hasher.update(last);
            (hasher.finalize().into(), shorter)
        })
    }
}

/// The one streaming SHA-256: feed it pieces with [`HashWriter::update`],
/// or write an encoding into it ([`std::io::Write`]) so it is hashed
/// without being built.
#[derive(Clone, Default)]
pub struct HashWriter(Sha256);

impl HashWriter {
    /// Hash `bytes` next.
    pub fn update(&mut self, bytes: impl AsRef<[u8]>) {
        self.0.update(bytes);
    }

    /// The SHA-256 of everything written.
    #[must_use]
    pub fn finalize(self) -> [u8; 32] {
        self.0.finalize().into()
    }
}

impl std::io::Write for HashWriter {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        self.0.update(bytes);
        Ok(bytes.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

/// The SHA-256 of `value`'s compact JSON rendering (the bytes
/// `serde_json::to_vec` produces), hashed while it serializes. `None` if
/// serialization failed.
pub fn json_sha256(value: &(impl serde::Serialize + ?Sized)) -> Option<[u8; 32]> {
    let mut writer = HashWriter::default();
    serde_json::to_writer(&mut writer, value).ok()?;
    Some(writer.finalize())
}

/// What one streaming pass over a value's compact JSON rendering learned.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct JsonFingerprint {
    /// The [`sha256`] of the rendering's bytes.
    pub digest: String,
    /// The rendering's length in UTF-16 units.
    pub utf16_units: usize,
}

/// The [`JsonFingerprint`] of `value`'s compact rendering (`serde_json::to_string`),
/// without building the rendering: the digest and length are of exactly the
/// bytes `to_string` would produce. `None` if serialization failed.
pub fn fingerprint_json(value: &(impl serde::Serialize + ?Sized)) -> Option<JsonFingerprint> {
    struct Tee {
        hasher: Sha256,
        utf16_units: usize,
    }
    impl std::io::Write for Tee {
        fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
            self.hasher.update(bytes);
            self.utf16_units += crate::json_size::utf16_units_of_utf8(bytes);
            Ok(bytes.len())
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }
    // serde_json writes many tiny pieces; hash them in blocks.
    let mut tee = std::io::BufWriter::with_capacity(
        64 * 1024,
        Tee {
            hasher: Sha256::new(),
            utf16_units: 0,
        },
    );
    serde_json::to_writer(&mut tee, value).ok()?;
    let tee = tee.into_inner().ok()?;
    Some(JsonFingerprint {
        digest: hex::encode(tee.hasher.finalize()),
        utf16_units: tee.utf16_units,
    })
}

/// Copy `reader` into `writer` in fixed-size blocks, returning the byte count
/// and the [`sha256`] of exactly the bytes copied, so a large file is hashed
/// without being held in memory.
pub fn copy_hashed(
    mut reader: impl std::io::Read,
    mut writer: impl std::io::Write,
) -> std::io::Result<(u64, String)> {
    let mut hasher = Sha256::new();
    let mut block = vec![0_u8; 64 * 1024];
    let mut len = 0_u64;
    loop {
        let read = match reader.read(&mut block) {
            Ok(0) => break,
            Ok(read) => read,
            Err(error) if error.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(error) => return Err(error),
        };
        hasher.update(&block[..read]);
        writer.write_all(&block[..read])?;
        len += read as u64;
    }
    Ok((len, hex::encode(hasher.finalize())))
}

/// What canonical JSON does with `null` object members.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Nulls {
    /// Keep them: for configuration a server reads, where `null` is a value.
    Keep,
    /// Drop them, so equal identities serialize to equal bytes.
    Drop,
}

/// Keys sorted recursively, with `null` object members handled by `nulls`
/// (array items stay as they are). The one canonical form of a JSON value.
#[must_use]
pub fn canonical_json(value: Value, nulls: Nulls) -> Value {
    match value {
        Value::Object(map) => {
            let mut entries = map
                .into_iter()
                .filter(|(_, v)| nulls == Nulls::Keep || !v.is_null())
                .collect::<Vec<_>>();
            entries.sort_by(|a, b| a.0.cmp(&b.0));
            Value::Object(
                entries
                    .into_iter()
                    .map(|(key, value)| (key, canonical_json(value, nulls)))
                    .collect(),
            )
        }
        Value::Array(items) => Value::Array(
            items
                .into_iter()
                .map(|item| canonical_json(item, nulls))
                .collect(),
        ),
        scalar => scalar,
    }
}

/// Open `path` for reading without blocking; when `unfollowed` is true, refuse
/// a final symlink (`O_NOFOLLOW` on Unix, `FILE_FLAG_OPEN_REPARSE_POINT` on
/// Windows) and confirm via `fstat` that the opened handle is a regular file.
fn open_regular_file(
    path: &std::path::Path,
    unfollowed: bool,
) -> std::io::Result<(std::fs::File, std::fs::Metadata)> {
    let mut options = std::fs::OpenOptions::new();
    options.read(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        let nofollow = if unfollowed { libc::O_NOFOLLOW } else { 0 };
        options.custom_flags(nofollow | libc::O_NONBLOCK);
    }
    #[cfg(windows)]
    if unfollowed {
        use std::os::windows::fs::OpenOptionsExt;
        // FILE_FLAG_OPEN_REPARSE_POINT: open a symlink itself, not its target.
        options.custom_flags(0x0020_0000);
    }
    let file = options.open(path)?;
    let metadata = file.metadata()?;
    if !metadata.is_file() {
        return Err(std::io::Error::other("not a regular file"));
    }
    Ok((file, metadata))
}

fn stream_regular_sha256(
    path: &std::path::Path,
    unfollowed: bool,
    expected: Option<crate::stamp::SourceStamp>,
    stopped: &(dyn Fn() -> bool + Sync),
) -> Option<String> {
    use std::io::Read;

    if stopped() {
        return None;
    }
    let (mut file, metadata) = open_regular_file(path, unfollowed).ok()?;
    let before = crate::stamp::cache_stamp(&metadata)?;
    if expected.is_some_and(|expected| expected != before) {
        return None;
    }
    let mut hash = HashWriter::default();
    let mut buffer = vec![0_u8; 64 * 1024].into_boxed_slice();
    loop {
        if stopped() {
            return None;
        }
        let length = match file.read(&mut buffer) {
            Ok(0) => break,
            Ok(length) => length,
            Err(error) if error.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(_) => return None,
        };
        hash.update(&buffer[..length]);
    }
    let after = crate::stamp::cache_stamp(&file.metadata().ok()?)?;
    let current = if unfollowed {
        std::fs::symlink_metadata(path).ok()?
    } else {
        std::fs::metadata(path).ok()?
    };
    (before == after && current.is_file() && crate::stamp::cache_stamp(&current) == Some(before))
        .then(|| hex::encode(hash.finalize()))
}

/// Stream-hash a regular file at `path` in fixed 64 KiB blocks without
/// following a final symlink, requiring its [`crate::stamp::cache_stamp`] to
/// match `expected` (when `Some`) and remain unchanged across the read.
pub fn stamped_sha256(
    path: &std::path::Path,
    expected: Option<crate::stamp::SourceStamp>,
    stopped: &(dyn Fn() -> bool + Sync),
) -> Option<String> {
    stream_regular_sha256(path, true, expected, stopped)
}

/// Whether the source at `path` still holds the bytes named by `digest` (`None`
/// when unreadable or concurrently modified). A `settled_stamp` recorded at
/// ingest whose size differs rejects immediately without reading; one that
/// still matches [`crate::stamp::SourceStamp::of`] proves equality without
/// reading; otherwise the file is stream-hashed in fixed-size blocks.
pub fn source_matches_stamp_or_sha256(
    path: &std::path::Path,
    digest: &str,
    settled_stamp: Option<&crate::stamp::SourceStamp>,
) -> Option<bool> {
    let meta = std::fs::metadata(path).ok()?;
    source_matches_metadata(path, &meta, digest, settled_stamp)
}

/// [`source_matches_stamp_or_sha256`] of a file whose metadata the caller
/// already read (following links; an `lstat` of a file that is no link):
/// no second stat.
pub fn source_matches_metadata(
    path: &std::path::Path,
    meta: &std::fs::Metadata,
    digest: &str,
    settled_stamp: Option<&crate::stamp::SourceStamp>,
) -> Option<bool> {
    if settled_stamp.is_some_and(|recorded| recorded.size != meta.len()) {
        return Some(false);
    }
    if settled_stamp.is_some() && crate::stamp::SourceStamp::of(meta).as_ref() == settled_stamp {
        return Some(true);
    }
    stream_regular_sha256(path, false, None, &|| false).map(|actual| actual == digest)
}

#[cfg(test)]
mod tests;
