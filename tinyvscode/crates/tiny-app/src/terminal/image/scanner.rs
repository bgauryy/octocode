//! The streaming pre-scanner: forwards terminal bytes and intercepts Kitty APC, `iTerm2`
//! `OSC 1337`, `OSC 7` CWD, `OSC 133` prompt marks, and DEC Private Mode `2026` synchronized
//! output (`CSI ? 2026 h`, `CSI ? 2026 l`, `CSI ? 2026 $ p`).

use super::kitty::{self, PendingKitty};
use super::{MAX_ESCAPE_BUFFER_BYTES, ScannerCommand, iterm, osc};

const MAX_CSI_DEC_BYTES: usize = 64;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ScanState {
    Ground,
    AfterEsc,
    /// Saw `ESC [`, checking whether the first byte is `?` (DEC private mode).
    CsiStart,
    /// Inside `ESC [ ? ...`, collecting DEC private mode parameters/intermediates.
    CsiDec,
    /// Inside `ESC _` (`APC`), waiting for `ESC \` or `0x9C`.
    Apc,
    ApcEsc,
    /// Inside `ESC ]` (`OSC`), waiting for `BEL` (`0x07`), `ESC \`, or `0x9C`.
    Osc,
    OscEsc,
}

/// Streaming byte pre-scanner that intercepts Kitty APC graphics, `iTerm2` `OSC 1337` images,
/// `OSC 7` working-directory notifications, `OSC 133` prompt marks, and DEC Mode `2026`
/// synchronized output while forwarding all other terminal sequences untouched.
pub struct EscapeScanner {
    state: ScanState,
    buf: Vec<u8>,
    overflowed: bool,
    sync_mode: bool,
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
            sync_mode: false,
            pending_kitty: None,
        }
    }

    /// Scans `input`, appending non-intercepted terminal bytes to `passthrough` and pushing
    /// parsed image/CWD/sync commands into `commands`.
    pub fn feed(
        &mut self,
        input: &[u8],
        passthrough: &mut Vec<u8>,
        commands: &mut Vec<ScannerCommand>,
    ) {
        for &byte in input {
            self.step(byte, passthrough, commands);
        }
    }

    fn step(&mut self, byte: u8, passthrough: &mut Vec<u8>, commands: &mut Vec<ScannerCommand>) {
        match self.state {
            ScanState::Ground => {
                if byte == 0x1B {
                    self.state = ScanState::AfterEsc;
                } else {
                    passthrough.push(byte);
                }
            }
            ScanState::AfterEsc => self.step_after_esc(byte, passthrough, commands),
            ScanState::CsiStart => {
                if byte == b'?' {
                    self.buf.clear();
                    self.buf.push(b'?');
                    self.state = ScanState::CsiDec;
                } else if byte == 0x1B {
                    passthrough.push(0x1B);
                    passthrough.push(b'[');
                    self.state = ScanState::AfterEsc;
                } else {
                    passthrough.push(0x1B);
                    passthrough.push(b'[');
                    passthrough.push(byte);
                    self.state = ScanState::Ground;
                }
            }
            ScanState::CsiDec => self.step_csi_dec(byte, passthrough, commands),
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

    fn step_after_esc(
        &mut self,
        byte: u8,
        passthrough: &mut Vec<u8>,
        commands: &mut Vec<ScannerCommand>,
    ) {
        match byte {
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
            b'[' => {
                self.state = ScanState::CsiStart;
            }
            b'c' => {
                passthrough.push(0x1B);
                passthrough.push(b'c');
                flush(passthrough, commands);
                if self.sync_mode {
                    self.sync_mode = false;
                    commands.push(ScannerCommand::EndSyncUpdate);
                }
                commands.push(ScannerCommand::FullReset);
                self.state = ScanState::Ground;
            }
            0x1B => passthrough.push(0x1B),
            other => {
                passthrough.push(0x1B);
                passthrough.push(other);
                self.state = ScanState::Ground;
            }
        }
    }

    fn step_csi_dec(
        &mut self,
        byte: u8,
        passthrough: &mut Vec<u8>,
        commands: &mut Vec<ScannerCommand>,
    ) {
        if (0x20..=0x3F).contains(&byte) && self.buf.len() < MAX_CSI_DEC_BYTES {
            self.buf.push(byte);
            return;
        }
        if (0x40..=0x7E).contains(&byte) {
            self.finish_csi_dec(byte, passthrough, commands);
            self.state = ScanState::Ground;
            return;
        }
        passthrough.push(0x1B);
        passthrough.push(b'[');
        passthrough.extend_from_slice(&self.buf);
        self.buf.clear();
        if byte == 0x1B {
            self.state = ScanState::AfterEsc;
        } else {
            passthrough.push(byte);
            self.state = ScanState::Ground;
        }
    }

    fn finish_csi_dec(
        &mut self,
        final_byte: u8,
        passthrough: &mut Vec<u8>,
        commands: &mut Vec<ScannerCommand>,
    ) {
        if self.buf == b"?2026$" && final_byte == b'p' {
            flush(passthrough, commands);
            let pm = if self.sync_mode { b'1' } else { b'2' };
            commands.push(ScannerCommand::PtyReply(vec![
                0x1B, b'[', b'?', b'2', b'0', b'2', b'6', b';', pm, b'$', b'y',
            ]));
            self.buf.clear();
            return;
        }
        if self.buf == b"?2026" && (final_byte == b'h' || final_byte == b'l') {
            flush(passthrough, commands);
            self.sync_mode = final_byte == b'h';
            commands.push(if self.sync_mode {
                ScannerCommand::BeginSyncUpdate
            } else {
                ScannerCommand::EndSyncUpdate
            });
            self.buf.clear();
            return;
        }
        let has_compound_2026 = (final_byte == b'h' || final_byte == b'l')
            && self.buf.starts_with(b"?")
            && !self
                .buf
                .iter()
                .any(|b| !(b.is_ascii_digit() || *b == b';' || *b == b'?'))
            && self.buf[1..]
                .split(|&b| b == b';')
                .any(|part| part == b"2026");

        passthrough.push(0x1B);
        passthrough.push(b'[');
        passthrough.extend_from_slice(&self.buf);
        passthrough.push(final_byte);
        self.buf.clear();

        if has_compound_2026 {
            flush(passthrough, commands);
            self.sync_mode = final_byte == b'h';
            commands.push(if self.sync_mode {
                ScannerCommand::BeginSyncUpdate
            } else {
                ScannerCommand::EndSyncUpdate
            });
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
        if self.buf.starts_with(b"7501;") {
            flush(passthrough, commands);
            if let Some(action) = super::program_status::parse_osc7501(&self.buf[5..]) {
                match action {
                    super::Osc7501Action::QueryCapability => {
                        commands.push(ScannerCommand::PtyReply(b"\x1b]7501;1\x1b\\".to_vec()));
                    }
                    other => commands.push(ScannerCommand::ProgramStatus(other)),
                }
            }
            self.buf.clear();
            return;
        }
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
