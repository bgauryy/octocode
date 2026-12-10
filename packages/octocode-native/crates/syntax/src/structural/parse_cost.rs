//! What a structural parse of a source costs in memory, estimated from its
//! bytes before it is parsed: a minified one-line file holds as many nodes
//! as a long file of the same size, so its byte length alone says too little.

/// Memory one token of source costs a parse and its matching, measured on a
/// minified one-line file (the densest source: about 580 bytes of memory per
/// source byte, a token a byte).
pub const BYTES_PER_TOKEN: usize = 600;

/// The tokens of `bytes`, counted as runs of word bytes and single other
/// non-space bytes: what a grammar's lexer would cut it into, at most.
///
/// A token starts at a word byte after a non-word byte (or at the start) and
/// at every other byte that is not whitespace, so each byte adds 0 or 1 by
/// its own class and its predecessor's: no running state, which lets the
/// count of each chunk sum in byte lanes the compiler vectorizes. Every scan
/// that admits a file to a parse runs this over its whole text.
#[must_use]
pub(super) fn tokens(bytes: &[u8]) -> usize {
    /// Bytes summed in one `u8` before widening: each adds at most 1.
    const CHUNK: usize = u8::MAX as usize;
    let Some((&first, rest)) = bytes.split_first() else {
        return 0;
    };
    let mut total = usize::from(word(first) | !space(first));
    let before = &bytes[..rest.len()];
    for (before, bytes) in before.chunks(CHUNK).zip(rest.chunks(CHUNK)) {
        let mut chunk = 0_u8;
        for (&previous, &byte) in before.iter().zip(bytes) {
            let current = word(byte);
            chunk += u8::from(current & !word(previous)) + u8::from(!current & !space(byte));
        }
        total += usize::from(chunk);
    }
    total
}

/// An identifier byte: ASCII letter or digit, `_`, or any byte of a non-ASCII
/// character. Branch-free, so a loop over bytes vectorizes.
#[inline]
fn word(byte: u8) -> bool {
    ((byte | 0x20).wrapping_sub(b'a') < 26)
        | (byte.wrapping_sub(b'0') < 10)
        | (byte == b'_')
        | (byte >= 0x80)
}

/// [`u8::is_ascii_whitespace`], branch-free.
#[inline]
fn space(byte: u8) -> bool {
    (byte == b' ') | (byte == b'\t') | (byte == b'\n') | (byte == 0x0C) | (byte == b'\r')
}

/// The memory a parse of `bytes` and the matching over it is estimated to hold.
#[must_use]
pub fn parse_cost(bytes: &[u8]) -> usize {
    tokens(bytes).saturating_mul(BYTES_PER_TOKEN)
}

/// The most memory one parse may be estimated to hold: the documented memory
/// budget ([`octocode_engine::memory::MEMORY`]), which also bounds the whole files
/// admitted at once ([`octocode_engine::memory::WHOLE_FILES`]). A scan reads it once,
/// on the thread that starts it.
#[must_use]
pub fn parse_budget() -> usize {
    #[cfg(test)]
    if let Some(budget) = test_budget::get() {
        return budget;
    }
    octocode_engine::memory::MEMORY.limit()
}

#[cfg(test)]
pub(crate) mod test_budget;

#[cfg(test)]
mod tests;
