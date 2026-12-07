//! The streaming pre-scanner: forwards terminal bytes and intercepts the APC and OSC
//! sequences the other modules read.

use super::kitty::{self, PendingKitty};
use super::{MAX_ESCAPE_BUFFER_BYTES, ScannerCommand, iterm, osc};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ScanState {
    Ground,
    AfterEsc,
    /// Inside `ESC _` (`APC`), waiting for `ESC \` or `0x9C`.
    Apc,
    ApcEsc,
    /// Inside `ESC ]` (`OSC`), waiting for `BEL` (`0x07`), `ESC \`, or `0x9C`.
    Osc,
    OscEsc,
}

/// Streaming byte pre-scanner that intercepts Kitty APC graphics, `iTerm2` `OSC 1337` images,
/// and `OSC 7` working-directory notifications while forwarding all other terminal sequences
/// untouched.
pub struct EscapeScanner {
    state: ScanState,
    buf: Vec<u8>,
    overflowed: bool,
    pending_kitty: Option<PendingKitty>,
}

impl Default for EscapeScanner {
    fn default() -> Self {
        Self::new()
    }
}

/// Moves `passthrough` into a `FlushPassthrough` command when it holds bytes, so a command
/// that follows applies at the cursor those bytes leave.
fn flush(passthrough: &mut Vec<u8>, commands: &mut Vec<ScannerCommand>) {
    if !passthrough.is_empty() {
        commands.push(ScannerCommand::FlushPassthrough(std::mem::take(
            passthrough,
        )));
    }
}

impl EscapeScanner {
    pub fn new() -> Self {
        Self {
            state: ScanState::Ground,
            buf: Vec::new(),
            overflowed: false,
            pending_kitty: None,
        }
    }

    /// Scans `input`, appending non-intercepted terminal bytes to `passthrough` and pushing
    /// parsed image/CWD commands into `commands`.
    pub fn feed(
        &mut self,
        input: &[u8],
        passthrough: &mut Vec<u8>,
        commands: &mut Vec<ScannerCommand>,
    ) {
        for &byte in input {
            match self.state {
                ScanState::Ground => {
                    if byte == 0x1B {
                        self.state = ScanState::AfterEsc;
                    } else {
                        passthrough.push(byte);
                    }
                }
                ScanState::AfterEsc => match byte {
                    b'_' => {
                        self.buf.clear();
                        self.overflowed = false;
                        self.state = ScanState::Apc;
                    }
                    b']' => {
                        self.buf.clear();
                        self.overflowed = false;
                        self.state = ScanState::Osc;
                    }
                    0x1B => {
                        passthrough.push(0x1B);
                    }
                    other => {
                        passthrough.push(0x1B);
                        passthrough.push(other);
                        self.state = ScanState::Ground;
                    }
                },
                ScanState::Apc => match byte {
                    0x1B => self.state = ScanState::ApcEsc,
                    0x9C => {
                        self.finish_apc(passthrough, commands);
                        self.state = ScanState::Ground;
                    }
                    b => self.push_buf(b),
                },
                ScanState::ApcEsc => {
                    if byte == b'\\' {
                        self.finish_apc(passthrough, commands);
                        self.state = ScanState::Ground;
                    } else {
                        self.push_buf(0x1B);
                        self.push_buf(byte);
                        self.state = ScanState::Apc;
                    }
                }
                ScanState::Osc => match byte {
                    0x07 | 0x9C => {
                        self.finish_osc(byte, None, passthrough, commands);
                        self.state = ScanState::Ground;
                    }
                    0x1B => self.state = ScanState::OscEsc,
                    b => self.push_buf(b),
                },
                ScanState::OscEsc => {
                    if byte == b'\\' {
                        self.finish_osc(0x1B, Some(b'\\'), passthrough, commands);
                        self.state = ScanState::Ground;
                    } else {
                        self.push_buf(0x1B);
                        self.push_buf(byte);
                        self.state = ScanState::Osc;
                    }
                }
            }
        }
    }

    fn push_buf(&mut self, byte: u8) {
        if !self.overflowed {
            if self.buf.len() < MAX_ESCAPE_BUFFER_BYTES {
                self.buf.push(byte);
            } else {
                self.buf.clear();
                self.overflowed = true;
            }
        }
    }

    fn finish_apc(&mut self, passthrough: &mut Vec<u8>, commands: &mut Vec<ScannerCommand>) {
        if self.overflowed {
            self.pending_kitty = None;
            return;
        }
        if self.buf.first() == Some(&b'G') {
            flush(passthrough, commands);
            let body = std::mem::take(&mut self.buf);
            kitty::handle_apc(&mut self.pending_kitty, &body[1..], commands);
        } else {
            passthrough.push(0x1B);
            passthrough.push(b'_');
            passthrough.extend_from_slice(&self.buf);
            passthrough.push(0x1B);
            passthrough.push(b'\\');
            self.buf.clear();
        }
    }

    fn finish_osc(
        &mut self,
        term1: u8,
        term2: Option<u8>,
        passthrough: &mut Vec<u8>,
        commands: &mut Vec<ScannerCommand>,
    ) {
        if self.overflowed {
            return;
        }
        if self.buf.starts_with(b"1337;") {
            flush(passthrough, commands);
            let body = std::mem::take(&mut self.buf);
            iterm::handle_osc(&body[5..], commands);
            return;
        }
        if self.buf.starts_with(b"7;") {
            if let Some(cwd) = osc::parse_osc7_cwd(&self.buf[2..]) {
                commands.push(ScannerCommand::CwdChanged(cwd));
            }
            self.buf.clear();
            return;
        }
        if self.buf.starts_with(b"133;") {
            flush(passthrough, commands);
            osc::parse_osc133(&self.buf[4..], commands);
            self.buf.clear();
            return;
        }
        // Forward all other OSC sequences (e.g. OSC 0/2 title, OSC 8 hyperlinks, OSC 52) to vte.
        passthrough.push(0x1B);
        passthrough.push(b']');
        passthrough.extend_from_slice(&self.buf);
        passthrough.push(term1);
        if let Some(t2) = term2 {
            passthrough.push(t2);
        }
        self.buf.clear();
    }
}
