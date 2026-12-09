//! Shell-integration OSC sequences: `OSC 7` (working directory) and `OSC 133` (prompt marks).

use std::path::PathBuf;

use super::ScannerCommand;

/// The path a `file://` URI names; `None` for another scheme, another host or a malformed escape.
/// An empty or `localhost` authority is this machine.
fn file_uri_to_path(uri: &str) -> Option<PathBuf> {
    let rest = uri.strip_prefix("file://")?;
    let rest = match rest.find('/')? {
        0 => rest,
        slash if rest[..slash].eq_ignore_ascii_case("localhost") => &rest[slash..],
        _ => return None,
    };
    let mut bytes = Vec::with_capacity(rest.len());
    let mut input = rest.bytes();
    while let Some(byte) = input.next() {
        if byte == b'%' {
            let high = char::from(input.next()?).to_digit(16)?;
            let low = char::from(input.next()?).to_digit(16)?;
            bytes.push(u8::try_from(high * 16 + low).ok()?);
        } else {
            bytes.push(byte);
        }
    }
    let path = String::from_utf8(bytes).ok()?;
    // `file:///C:/dir` on Windows: the slash before the drive letter is not part of the path.
    let windows_drive = cfg!(windows)
        && matches!(path.as_bytes(), [b'/', letter, b':', ..] if letter.is_ascii_alphabetic());
    Some(PathBuf::from(if windows_drive {
        &path[1..]
    } else {
        &path[..]
    }))
}

/// The directory of an `OSC 7` `file://host/path` URI.
pub(super) fn parse_osc7_cwd(raw: &[u8]) -> Option<PathBuf> {
    let uri = std::str::from_utf8(raw).ok()?.trim();
    if let Some(local) = file_uri_to_path(uri) {
        return Some(local);
    }
    // Shells commonly emit a local machine hostname (`file://MacBook.local/path`);
    // accept it only when the decoded path exists as a directory on this machine.
    let rest = uri.strip_prefix("file://")?;
    let slash = rest.find('/')?;
    let candidate = file_uri_to_path(&format!("file://{}", &rest[slash..]))?;
    candidate.is_dir().then_some(candidate)
}

/// Reads the body after `133;`: `A` starts a prompt, `B` starts input, `C` starts command output,
/// and `D[;exit_code]` finishes a command.
pub(super) fn parse_osc133(payload: &[u8], commands: &mut Vec<ScannerCommand>) {
    let Some(&kind) = payload.first() else {
        return;
    };
    match kind {
        b'A' => commands.push(ScannerCommand::PromptStart),
        b'B' => commands.push(ScannerCommand::CommandInput),
        b'C' => commands.push(ScannerCommand::CommandStart),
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
