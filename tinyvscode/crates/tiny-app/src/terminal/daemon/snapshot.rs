//! Cold scrollback snapshot: the UTF-8 tail of a terminal, bounded to the `state.redb` cap.

/// Truncates UTF-8 scrollback text on a clean newline boundary so the latest lines always fit
/// inside `max_bytes`.
pub fn encode_cold_snapshot(text: &str, max_bytes: usize) -> Option<Vec<u8>> {
    let trimmed = text.trim_end_matches(['\n', '\r', ' ']);
    if trimmed.is_empty() || max_bytes == 0 {
        return None;
    }
    let bytes = trimmed.as_bytes();
    if bytes.len() <= max_bytes {
        return Some(bytes.to_vec());
    }
    let start = bytes.len() - max_bytes;
    let next_nl = bytes[start..].iter().position(|&b| b == b'\n')?;
    let tail = &bytes[start + next_nl + 1..];
    (!tail.is_empty()).then(|| tail.to_vec())
}

/// Decodes a cold scrollback snapshot bounded to `4 MiB` of UTF-8 text.
pub fn decode_cold_snapshot(raw: &[u8]) -> Option<String> {
    const MAX_TEXT: usize = 4 << 20;
    if raw.is_empty() || raw.len() > MAX_TEXT {
        return None;
    }
    std::str::from_utf8(raw).ok().map(str::to_owned)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cold_snapshot_roundtrips_and_truncates_gracefully_within_cap() {
        let sample = "line 1 🚀\nline 2 שלום\nline 3 日本語\n".repeat(400);
        let compressed = encode_cold_snapshot(&sample, 512).unwrap();
        assert!(compressed.len() <= 512);
        let restored = decode_cold_snapshot(&compressed).unwrap();
        assert!(restored.contains("line 3 日本語"));
    }
}
