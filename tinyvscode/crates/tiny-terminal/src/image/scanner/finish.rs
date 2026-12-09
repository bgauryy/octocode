//! Terminal escape sequence completion handlers (`CSI ? 2026`, `APC`, `OSC`) for [`super::EscapeScanner`].

use super::super::{iterm, kitty, osc};
use super::{EscapeScanner, ScannerCommand, flush};

impl EscapeScanner {
    pub(super) fn finish_csi_dec(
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

    pub(super) fn finish_apc(
        &mut self,
        passthrough: &mut Vec<u8>,
        commands: &mut Vec<ScannerCommand>,
    ) {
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

    pub(super) fn finish_osc(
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
            if let Some(action) = super::super::program_status::parse_osc7501(&self.buf[5..]) {
                match action {
                    super::super::Osc7501Action::QueryCapability => {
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
