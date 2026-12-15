//! The one bounded read of a local source file and the one binary sniff.
//!
//! [`read_source_from`] reads an open source up to a limit, checking between
//! chunks (a cancel stops it). [`read_source`] opens without blocking (a FIFO cannot hang it), checks the
//! opened handle is a regular file, and reads through `take(limit + 1)`, so a
//! file grown past the limit since it was listed is refused without being
//! read whole. [`open_regular`] and [`read_regular`] also refuse a final
//! symlink, for a walk entry that may have been swapped since it was listed. [`sniff`] is the one
//! definition of binary content every tool applies. [`admit`] is the one
//! admission of complete bytes as text (whole-source sniff, then decode) that
//! every reader of a whole source calls; [`sniff`] alone judges the prefix of
//! a source that is streamed.

use std::borrow::Cow;
use std::io::Read;
use std::path::Path;

pub mod analysis;
mod stable;
#[cfg(any(test, feature = "test-hooks"))]
pub use stable::{BEFORE_PROOF, ProofRace};
pub use stable::{
    CHANGING_HINT, Prefix, Proved, Settled, Settling, Taken, changed_while_read,
    is_changed_while_read, unchanged_since,
};

/// Why [`read_source`] refused a path.
#[derive(Debug)]
pub enum ReadError {
    /// The length `fstat` or the capped read found, above the limit.
    TooLarge(u64),
    /// A FIFO, a device, a directory, or another non-regular file.
    NotRegular,
    Io(std::io::Error),
}

impl std::fmt::Display for ReadError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::TooLarge(len) => write!(f, "file is {len} bytes, above the read limit"),
            Self::NotRegular => f.write_str("not a regular file"),
            Self::Io(error) => write!(f, "{error}"),
        }
    }
}

/// Whether bytes are binary or text (see [`sniff`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BinaryVerdict {
    Text,
    Binary,
}

/// Bytes [`sniff`] inspects.
pub const SNIFF_BYTES: usize = 8192;

/// The one binary definition: a NUL byte, or a dense run of C0 control
/// bytes (over 5% of the first [`SNIFF_BYTES`], `text_control` bytes and
/// ANSI CSI sequences aside). UTF-8 validity is an encoding question, not a
/// binary one: Latin-1 and other 8-bit text is text ([`decode`]).
pub fn sniff(bytes: &[u8]) -> BinaryVerdict {
    if has_utf16_bom(bytes) {
        if bytes.len() < SNIFF_BYTES && !bytes.len().is_multiple_of(2) {
            return BinaryVerdict::Binary;
        }
        let mut end = bytes.len().min(SNIFF_BYTES) & !1;
        if end >= SNIFF_BYTES {
            let last = utf16_unit(bytes, end - 2);
            if (0xd800..=0xdbff).contains(&last) {
                end -= 2;
            }
        }
        return decode_unicode(&bytes[..end])
            .map_or(BinaryVerdict::Binary, |text| sniff(text.as_bytes()));
    }
    let sample = &bytes[..bytes.len().min(SNIFF_BYTES)];
    if sample.contains(&0) {
        return BinaryVerdict::Binary;
    }
    let mut counted = 0usize;
    let mut controls = 0usize;
    let mut i = 0;
    while i < sample.len() {
        if sample[i] == 0x1b && sample.get(i + 1) == Some(&0x5b) {
            i += 2;
            while i < sample.len() && !(0x40..=0x7e).contains(&sample[i]) {
                i += 1;
            }
            i += 1;
            continue;
        }
        counted += 1;
        if sample[i] < 0x20 && !text_control(sample[i]) {
            controls += 1;
        }
        i += 1;
    }
    if counted > 0 && controls * 20 > counted {
        BinaryVerdict::Binary
    } else {
        BinaryVerdict::Text
    }
}

/// A C0 control byte text holds: the whitespace controls, and the terminal
/// controls (bell, backspace, vertical tab, form feed, escape) that logs and
/// sources carry, which file(1) also counts as text. A stray one never makes a
/// file binary, however short; other C0 bytes count toward the density.
fn text_control(byte: u8) -> bool {
    matches!(byte, 0x07..=0x0d | 0x1b)
}

/// Only a declared UTF-16 byte order is recognized; unmarked bytes are not guessed.
pub fn has_utf16_bom(bytes: &[u8]) -> bool {
    bytes.starts_with(&[0xff, 0xfe]) || bytes.starts_with(&[0xfe, 0xff])
}

fn utf16_unit(bytes: &[u8], offset: usize) -> u16 {
    let pair = [bytes[offset], bytes[offset + 1]];
    if bytes.starts_with(&[0xff, 0xfe]) {
        u16::from_le_bytes(pair)
    } else {
        u16::from_be_bytes(pair)
    }
}

/// Strict Unicode decoding for consumers that must not infer a legacy encoding.
/// Coordinates refer to decoded text; callers retain the original bytes for digests.
pub(super) fn decode_unicode(bytes: &[u8]) -> Option<Cow<'_, str>> {
    if has_utf16_bom(bytes) {
        if !bytes.len().is_multiple_of(2) {
            return None;
        }
        let units = (2..bytes.len())
            .step_by(2)
            .map(|offset| utf16_unit(bytes, offset));
        char::decode_utf16(units)
            .collect::<Result<String, _>>()
            .ok()
            .map(Cow::Owned)
    } else {
        simdutf8::basic::from_utf8(&bytes[super::bom_len(bytes)..])
            .ok()
            .map(Cow::Borrowed)
    }
}

/// Whether a file whose first NUL byte follows `prefix` is binary: the NUL
/// lies in the first block [`sniff`] reads (ripgrep's rule that a NUL in the
/// first buffer makes a file binary), or the bytes before it are binary by
/// that sniff. A NUL past the first block cuts a text file, which a search
/// reads up to the NUL. `prefix` holds the bytes before the NUL.
pub fn is_binary_before_nul(prefix: &[u8]) -> bool {
    prefix.len() < SNIFF_BYTES || sniff(prefix) == BinaryVerdict::Binary
}

/// Whole-source binary validation, including late NULs and malformed declared UTF-16.
pub fn sniff_complete(bytes: &[u8]) -> BinaryVerdict {
    if has_utf16_bom(bytes) {
        return decode_unicode(bytes).map_or(BinaryVerdict::Binary, |text| {
            if text.contains('\0') {
                BinaryVerdict::Binary
            } else {
                sniff(text.as_bytes())
            }
        });
    }
    if bytes.contains(&0) {
        BinaryVerdict::Binary
    } else {
        sniff(bytes)
    }
}

/// How [`Decoded::text`] came from its bytes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Charset {
    /// Valid UTF-8, a leading BOM aside.
    Utf8,
    /// BOM-marked UTF-16.
    Utf16,
    /// 8-bit text: one char per byte ([`Decoded::interior`]).
    Latin1,
    /// UTF-8 with stray bytes, each run replaced by U+FFFD.
    Lossy,
}

/// Text decoded from file bytes, how, and the warning when it was not UTF-8.
#[derive(Debug, PartialEq, Eq)]
pub struct Decoded<'a> {
    pub text: Cow<'a, str>,
    pub charset: Charset,
    pub warning: Option<&'static str>,
}

/// The warning on text with stray non-UTF-8 bytes replaced.
pub const LOSSY_WARNING: &str = "Not valid UTF-8: invalid bytes were replaced with U+FFFD.";

/// The warning on 8-bit text decoded as Latin-1.
pub const LATIN1_WARNING: &str = "Not valid UTF-8: decoded as Latin-1 (ISO-8859-1); characters from other 8-bit encodings may be approximate, and byte offsets count the decoded UTF-8 text.";

/// Source text from file bytes: UTF-8 when valid; otherwise the encoding
/// fallback is flagged with a warning. Bytes holding no valid non-ASCII
/// UTF-8 sequence decode as Latin-1 (ISO-8859-1), one char per byte; text
/// that is mostly UTF-8 keeps it and replaces the stray bytes (U+FFFD).
/// `bytes` start a file: a leading UTF-8 BOM is not text of line 1 (as
/// editors and localSearch show it), so no decoding keeps it.
pub fn decode(bytes: &[u8]) -> Decoded<'_> {
    if has_utf16_bom(bytes)
        && let Some(text) = decode_unicode(bytes)
    {
        return Decoded {
            text,
            charset: Charset::Utf16,
            warning: Some(UTF16_WARNING),
        };
    }
    Decoded::interior(&bytes[super::bom_len(bytes)..])
}

impl<'a> Decoded<'a> {
    /// [`decode`] of bytes that do not start a file (a window that begins
    /// at a later line): no byte-order mark can lead them, so every U+FEFF
    /// they hold is text.
    pub fn interior(bytes: &'a [u8]) -> Self {
        if let Ok(text) = simdutf8::basic::from_utf8(bytes) {
            return Self {
                text: Cow::Borrowed(text),
                charset: Charset::Utf8,
                warning: None,
            };
        }
        if !latin1_text(bytes) {
            return Self {
                text: String::from_utf8_lossy(bytes),
                charset: Charset::Lossy,
                warning: Some(LOSSY_WARNING),
            };
        }
        Self {
            text: Cow::Owned(bytes.iter().map(|&byte| char::from(byte)).collect()),
            charset: Charset::Latin1,
            warning: Some(LATIN1_WARNING),
        }
    }
}

/// Whether bytes that are not UTF-8 decode as Latin-1 in
/// [`Decoded::interior`]: they hold no valid non-ASCII UTF-8 sequence, so
/// they are 8-bit text, not UTF-8 with stray bytes.
fn latin1_text(bytes: &[u8]) -> bool {
    !bytes.utf8_chunks().any(|chunk| !chunk.valid().is_ascii())
}

/// The offset in [`Decoded::interior`]`(bytes).text` of byte `raw` of
/// `bytes`: unchanged for UTF-8, one more per non-ASCII byte before it for
/// Latin-1 (each is a two-byte char), else the length of the lossy decode
/// of the bytes before it.
pub fn interior_offset(bytes: &[u8], raw: usize) -> usize {
    let raw = raw.min(bytes.len());
    if simdutf8::basic::from_utf8(bytes).is_ok() {
        raw
    } else if latin1_text(bytes) {
        raw + bytes[..raw].iter().filter(|byte| !byte.is_ascii()).count()
    } else {
        String::from_utf8_lossy(&bytes[..raw]).len()
    }
}

/// One file's bytes, read whole within a limit.
#[derive(Debug)]
pub struct Source {
    pub bytes: Vec<u8>,
    /// Metadata of the opened handle, taken after the read, which no write
    /// moved ([`Settling`]): it describes the bytes read.
    pub metadata: std::fs::Metadata,
}

impl Source {
    /// [`admit`] of the bytes read.
    pub fn admit(&self, decoding: Decoding) -> Result<Decoded<'_>, Refusal> {
        admit(&self.bytes, decoding)
    }
}

/// How far [`admit`] goes to turn bytes into text.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Decoding {
    /// Any 8-bit text: UTF-8, BOM-marked UTF-16, else Latin-1 or lossy UTF-8
    /// with a warning ([`decode`]). For readers that show text.
    Lenient,
    /// Only UTF-8 and BOM-marked UTF-16 (`decode_unicode`). For readers
    /// that parse or sync the text and must not infer a legacy encoding.
    Unicode,
}

/// Why [`admit`] refused complete bytes as text.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refusal {
    /// [`sniff_complete`] calls the bytes binary.
    Binary,
    /// [`Decoding::Unicode`] only: neither UTF-8 nor BOM-marked UTF-16.
    NotUnicode,
}

impl std::fmt::Display for Refusal {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Binary => "binary content",
            Self::NotUnicode => "not valid UTF-8 or BOM-marked UTF-16 text",
        })
    }
}

/// The one admission of a complete source as text: refused when binary
/// ([`sniff_complete`]), else decoded as `decoding` says. The text borrows
/// `bytes` when they are UTF-8; callers keep `bytes` for digests, since
/// coordinates refer to the decoded text.
pub fn admit(bytes: &[u8], decoding: Decoding) -> Result<Decoded<'_>, Refusal> {
    if sniff_complete(bytes) == BinaryVerdict::Binary {
        return Err(Refusal::Binary);
    }
    match decoding {
        Decoding::Lenient => Ok(decode(bytes)),
        Decoding::Unicode => decode_unicode(bytes)
            .map(|text| Decoded {
                text,
                charset: if has_utf16_bom(bytes) {
                    Charset::Utf16
                } else {
                    Charset::Utf8
                },
                warning: has_utf16_bom(bytes).then_some(UTF16_WARNING),
            })
            .ok_or(Refusal::NotUnicode),
    }
}

/// The warning on text decoded from BOM-marked UTF-16.
const UTF16_WARNING: &str = "Decoded BOM-marked UTF-16; byte offsets count the decoded UTF-8 text, while snapshots identify the original file bytes.";

/// Open a regular file without blocking and without following a final
/// symlink; `fstat` the handle to confirm it is one. The path can be swapped
/// (for a symlink, FIFO or directory) between a walk and the open; checking
/// the opened handle closes that window.
pub fn open_regular(path: &Path) -> std::io::Result<(std::fs::File, std::fs::Metadata)> {
    let file = open_nonblocking(path, true)?;
    let metadata = file.metadata()?;
    if !metadata.is_file() {
        return Err(std::io::Error::other(
            "not a regular file when opened (the path changed after the walk)",
        ));
    }
    Ok((file, metadata))
}

/// Open for reading without blocking; `unfollowed` refuses a final symlink.
fn open_nonblocking(path: &Path, unfollowed: bool) -> std::io::Result<std::fs::File> {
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
    options.open(path)
}

/// The bytes of the regular file at `path`, at most `limit`.
pub fn read_source(path: &Path, limit: u64) -> Result<Source, ReadError> {
    read_bounded(path, limit, false)
}

/// [`read_source`] of a walk entry re-read after the walk: it also refuses a
/// final symlink, as [`open_regular`] does, so an entry swapped for a link
/// since it was listed is never followed.
pub fn read_regular(path: &Path, limit: u64) -> Result<Source, ReadError> {
    read_bounded(path, limit, true)
}

/// The bounded read behind [`read_source`] and [`read_regular`];
/// `unfollowed` refuses a final symlink. It returns only a stable read
/// ([`Settling`]): one a write moved under is made again from a fresh open,
/// and a file that keeps changing fails as [`changed_while_read`].
fn read_bounded(path: &Path, limit: u64, unfollowed: bool) -> Result<Source, ReadError> {
    #[cfg(any(test, feature = "test-hooks"))]
    read_watch::note(path);
    let mut settling = Settling::default();
    loop {
        let file = open_nonblocking(path, unfollowed).map_err(ReadError::Io)?;
        let opened = file.metadata().map_err(ReadError::Io)?;
        if !opened.is_file() {
            return Err(ReadError::NotRegular);
        }
        if opened.len() > limit {
            return Err(ReadError::TooLarge(opened.len()));
        }
        let bytes = read_source_from(
            &file,
            Vec::with_capacity(usize::try_from(opened.len()).unwrap_or(0)),
            limit,
            || {
                #[cfg(test)]
                tests::during_bounded_read();
                Ok(())
            },
        )?;
        match settling.settled(&file, &opened) {
            Settled::Stable(metadata) => {
                return Ok(Source {
                    bytes,
                    metadata: *metadata,
                });
            }
            Settled::Again => {}
            Settled::Unsettled => return Err(ReadError::Io(changed_while_read())),
        }
    }
}

/// Tests: the files a bounded read ([`read_source`], [`read_regular`]) opened
/// under a root a test watches ([`read_watch::Watch`]), whichever crate read
/// them: a test above the engine counts the sources a call read. Nothing is
/// recorded while no test watches.
#[cfg(any(test, feature = "test-hooks"))]
pub mod read_watch {
    use std::collections::BTreeSet;
    use std::path::{Path, PathBuf};
    use std::sync::Mutex;
    use std::sync::atomic::{AtomicUsize, Ordering};

    /// How many watches are open: a read checks this alone while none is.
    static OPEN: AtomicUsize = AtomicUsize::new(0);
    /// Each open watch's root and the files read under it.
    static WATCHES: Mutex<Vec<(PathBuf, BTreeSet<PathBuf>)>> = Mutex::new(Vec::new());

    /// The files read under one root while this lives.
    pub struct Watch(PathBuf);

    impl Watch {
        /// Watches `root` (canonicalized when it resolves).
        #[must_use]
        pub fn under(root: &Path) -> Self {
            let root = root.canonicalize().unwrap_or_else(|_| root.to_path_buf());
            WATCHES
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .push((root.clone(), BTreeSet::new()));
            OPEN.fetch_add(1, Ordering::SeqCst);
            Self(root)
        }

        /// How many distinct files were read under the root so far.
        #[must_use]
        pub fn files(&self) -> usize {
            WATCHES
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .iter()
                .find(|(root, _)| *root == self.0)
                .map_or(0, |(_, read)| read.len())
        }
    }

    impl Drop for Watch {
        fn drop(&mut self) {
            let mut watches = WATCHES
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            if let Some(at) = watches.iter().position(|(root, _)| *root == self.0) {
                watches.remove(at);
            }
            OPEN.fetch_sub(1, Ordering::SeqCst);
        }
    }

    pub(super) fn note(path: &Path) {
        if OPEN.load(Ordering::SeqCst) == 0 {
            return;
        }
        let path = path.canonicalize().unwrap_or_else(|_| path.to_path_buf());
        for (root, read) in WATCHES
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .iter_mut()
        {
            if path.starts_with(root.as_path()) {
                read.insert(path.clone());
            }
        }
    }
}

/// Bytes [`read_source_from`] reads between two checks.
const READ_CHUNK_BYTES: u64 = 64 * 1024;

/// `prefix` (the bytes already read from `reader`) followed by the rest of
/// `reader`, at most `limit` bytes in all: the one bounded read of an open
/// source. It reads through `take(limit + 1)`, so a source grown past the
/// limit fails as [`ReadError::TooLarge`] (with the length read) without
/// being read whole. `check` runs before each chunk; its error (a cancel)
/// ends the read as [`ReadError::Io`].
pub fn read_source_from(
    reader: impl Read,
    prefix: Vec<u8>,
    limit: u64,
    mut check: impl FnMut() -> std::io::Result<()>,
) -> Result<Vec<u8>, ReadError> {
    let mut bytes = prefix;
    let held = u64::try_from(bytes.len()).unwrap_or(u64::MAX);
    let mut reader = reader.take(limit.saturating_add(1).saturating_sub(held));
    loop {
        check().map_err(ReadError::Io)?;
        let read = (&mut reader)
            .take(READ_CHUNK_BYTES)
            .read_to_end(&mut bytes)
            .map_err(ReadError::Io)?;
        if read == 0 {
            break;
        }
    }
    let read = u64::try_from(bytes.len()).unwrap_or(u64::MAX);
    if read > limit {
        return Err(ReadError::TooLarge(read));
    }
    Ok(bytes)
}

#[cfg(test)]
mod tests;
