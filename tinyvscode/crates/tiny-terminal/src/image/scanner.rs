//! The streaming pre-scanner: forwards terminal bytes and intercepts Kitty APC, `iTerm2`
//! `OSC 1337`, `OSC 7` CWD, `OSC 133` prompt marks, and DEC Private Mode `2026` synchronized
//! output (`CSI ? 2026 h`, `CSI ? 2026 l`, `CSI ? 2026 $ p`).

mod finish;

use super::kitty::PendingKitty;
use super::{MAX_ESCAPE_BUFFER_BYTES, ScannerCommand};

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
pub(super) fn flush(passthrough: &mut Vec<u8>, commands: &mut Vec<ScannerCommand>) {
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

    #[inline]
    pub fn is_ground(&self) -> bool {
        self.state == ScanState::Ground
    }

    /// Scans `input`, appending non-intercepted terminal bytes to `passthrough` and pushing
    /// parsed image/CWD/sync commands into `commands`.
    pub fn feed(
        &mut self,
        input: &[u8],
        passthrough: &mut Vec<u8>,
        commands: &mut Vec<ScannerCommand>,
    ) {
        let mut i = 0;
        while i < input.len() {
            match self.state {
                ScanState::Ground => {
                    if let Some(rel) = input[i..].iter().position(|&b| b == 0x1B) {
                        if rel > 0 {
                            passthrough.extend_from_slice(&input[i..i + rel]);
                        }
                        self.state = ScanState::AfterEsc;
                        i += rel + 1;
                    } else {
                        passthrough.extend_from_slice(&input[i..]);
                        break;
                    }
                }
                ScanState::Osc => {
                    if !self.scan_payload_until(
                        input,
                        &mut i,
                        |b| matches!(b, 0x07 | 0x1B | 0x9C),
                        passthrough,
                        commands,
                    ) {
                        break;
                    }
                }
                ScanState::Apc => {
                    if !self.scan_payload_until(
                        input,
                        &mut i,
                        |b| b == 0x1B || b == 0x9C,
                        passthrough,
                        commands,
                    ) {
                        break;
                    }
                }
                _ => {
                    self.step(input[i], passthrough, commands);
                    i += 1;
                }
            }
        }
    }

    fn scan_payload_until(
        &mut self,
        input: &[u8],
        i: &mut usize,
        is_delim: impl Fn(u8) -> bool,
        passthrough: &mut Vec<u8>,
        commands: &mut Vec<ScannerCommand>,
    ) -> bool {
        if let Some(rel) = input[*i..].iter().copied().position(is_delim) {
            if rel > 0 {
                self.push_slice(&input[*i..*i + rel]);
                *i += rel;
            }
            self.step(input[*i], passthrough, commands);
            *i += 1;
            true
        } else {
            self.push_slice(&input[*i..]);
            false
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

    fn push_slice(&mut self, bytes: &[u8]) {
        if !self.overflowed {
            if self.buf.len().saturating_add(bytes.len()) <= MAX_ESCAPE_BUFFER_BYTES {
                self.buf.extend_from_slice(bytes);
            } else {
                self.buf.clear();
                self.overflowed = true;
            }
        }
    }
}
