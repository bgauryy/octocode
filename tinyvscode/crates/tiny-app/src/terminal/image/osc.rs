//! Shell-integration OSC sequences: `OSC 7` (working directory) and `OSC 133` (prompt marks).

use std::path::PathBuf;

use super::ScannerCommand;

/// The directory of an `OSC 7` `file://host/path` URI.
pub(super) fn parse_osc7_cwd(raw: &[u8]) -> Option<PathBuf> {
    let uri = std::str::from_utf8(raw).ok()?.trim();
    let rest = uri.strip_prefix("file://")?;
    let slash = rest.find('/')?;
    // Ignore remote hostnames unless empty or `localhost` (or matching local host).
    let host = &rest[..slash];
    let path_encoded = &rest[slash..];
    if !host.is_empty() && !host.eq_ignore_ascii_case("localhost") {
        // Still allow if the path actually exists locally (shells commonly put `MacBook.local`).
        let decoded = percent_decode(path_encoded)?;
        let candidate = PathBuf::from(decoded);
        return candidate.is_dir().then_some(candidate);
    }
    let decoded = percent_decode(path_encoded)?;
    Some(PathBuf::from(decoded))
}

fn percent_decode(input: &str) -> Option<String> {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            let hi = hex_nibble(bytes[i + 1])?;
            let lo = hex_nibble(bytes[i + 2])?;
            out.push((hi << 4) | lo);
            i += 3;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    String::from_utf8(out).ok()
}

fn hex_nibble(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

/// Reads the body after `133;`: `A` starts a prompt, `D[;exit_code]` finishes a command.
pub(super) fn parse_osc133(payload: &[u8], commands: &mut Vec<ScannerCommand>) {
    let Some(&kind) = payload.first() else {
        return;
    };
    match kind {
        b'A' => commands.push(ScannerCommand::PromptStart),
        b'D' => {
            let code = payload.strip_prefix(b"D;").and_then(|rest| {
                let token = rest.split(|&b| b == b';').next().unwrap_or(rest);
                std::str::from_utf8(token).ok()?.trim().parse::<i32>().ok()
            });
            commands.push(ScannerCommand::CommandFinished(code));
        }
        _ => {}
    }
}
