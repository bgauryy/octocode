//! A scripted hover, definition preview or suggestion request, made again until the
//! language server answers.

use std::time::Instant;

use eframe::egui::{Context, Id};

use super::{PROBE_EVERY, PROBE_WAIT, Smoke, report};

/// What a scripted run asks a language server for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Probe {
    Hover,
    Preview,
    Complete,
}

/// A scripted request for the editor: a 1-based line and column (in characters), and a
/// number that is new each time it is made again.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LspProbe {
    pub kind: Probe,
    pub line: u32,
    pub column: u32,
    pub nonce: u64,
}

fn probe_id() -> Id {
    Id::unique("smoke-lsp-probe")
}

fn shown_id() -> Id {
    Id::unique("smoke-lsp-shown")
}

/// The scripted request the editor should make, if there is one.
pub fn lsp_probe(ctx: &Context) -> Option<LspProbe> {
    ctx.data(|data| data.get_temp(probe_id()))
}

/// The editor drew the server's answer to the scripted request: the picture may be taken.
pub fn lsp_shown(ctx: &Context) {
    ctx.data_mut(|data| data.insert_temp(shown_id(), true));
}

pub(super) fn probe_shown(ctx: &Context) -> bool {
    ctx.data(|data| data.get_temp::<bool>(shown_id()))
        .unwrap_or(false)
}

/// `<line>:<column>`, both 1-based.
pub(super) fn place(text: &str) -> Option<(u32, u32)> {
    let (line, column) = text.split_once(':')?;
    Some((line.trim().parse().ok()?, column.trim().parse().ok()?))
}

impl Smoke {
    /// Makes the scripted request again while it has no answer, and says whether the
    /// picture may be taken as far as it goes: answered, or waited for long enough.
    pub(super) fn probe_done(&mut self, ctx: &Context) -> bool {
        let Some((kind, line, column)) = self.probe else {
            return true;
        };
        if probe_shown(ctx) {
            if self.probe_sent.take().is_some() {
                report("tinyeditor: smoke: the language server's answer is on show");
            }
            return true;
        }
        let started = *self.probe_started.get_or_insert_with(Instant::now);
        if started.elapsed() >= PROBE_WAIT {
            if self.probe_sent.take().is_some() {
                report("tinyeditor: smoke: no answer from the language server to show");
            }
            return true;
        }
        if self
            .probe_sent
            .is_none_or(|sent| sent.elapsed() >= PROBE_EVERY)
        {
            self.probe_sent = Some(Instant::now());
            self.probe_nonce += 1;
            let probe = LspProbe {
                kind,
                line,
                column,
                nonce: self.probe_nonce,
            };
            ctx.data_mut(|data| data.insert_temp(probe_id(), probe));
        }
        false
    }
}
