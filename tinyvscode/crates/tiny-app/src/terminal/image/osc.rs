//! Shell-integration OSC sequences: `OSC 7` (working directory) and `OSC 133` (prompt marks).

use std::path::PathBuf;

use super::ScannerCommand;

/// The directory of an `OSC 7` `file://host/path` URI.
pub(super) fn parse_osc7_cwd(raw: &[u8]) -> Option<PathBuf> {
    let uri = std::str::from_utf8(raw).ok()?.trim();
    if let Some(local) = tiny_lsp::path_of(uri) {
        return Some(local);
    }
    // Shells commonly emit a local machine hostname (`file://MacBook.local/path`);
    // accept it only when the decoded path exists as a directory on this machine.
    let rest = uri.strip_prefix("file://")?;
    let slash = rest.find('/')?;
    let candidate = tiny_lsp::path_of(&format!("file://{}", &rest[slash..]))?;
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
