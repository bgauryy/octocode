//! The shipped build's stand-in for [scripted runs](smoke/mod.rs): the same names with nothing
//! behind them, so views publish their buttons and the frame loop ticks a run at no cost, and
//! none of the development tooling reaches the binary. The real module is compiled for tests
//! and with the `scripted` feature.

use eframe::egui::{Context, RawInput, Rect};

/// A scripted run. There is never one here, and the compiler knows it.
pub enum Smoke {}

#[expect(
    dead_code,
    reason = "the steps exist only so the frame loop reads the same in both builds"
)]
pub enum SmokeStep {
    Wait,
    Apply,
    Act(String),
    Picture,
}

impl Smoke {
    pub fn from_env() -> Option<Self> {
        None
    }

    pub fn finished(&self) -> bool {
        match *self {}
    }

    pub fn tick(&mut self, _ctx: &Context) -> SmokeStep {
        match *self {}
    }

    pub fn inject(&mut self, _ctx: &Context, _raw_input: &mut RawInput) {
        match *self {}
    }
}

#[expect(
    dead_code,
    reason = "the kinds exist only so the editor reads the same in both builds"
)]
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Probe {
    Hover,
    Preview,
    Complete,
}

pub struct LspProbe {
    pub kind: Probe,
    pub line: u32,
    pub column: u32,
    pub nonce: u64,
}

pub fn lsp_probe(_ctx: &Context) -> Option<LspProbe> {
    None
}

pub fn lsp_shown(_ctx: &Context) {}

pub fn is_active() -> bool {
    false
}

#[inline]
pub fn publish_button(_ctx: &Context, _label: &str, _rect: Rect) {}
