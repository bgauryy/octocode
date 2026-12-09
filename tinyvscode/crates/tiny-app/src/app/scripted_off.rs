//! The shipped build's stand-in for [scripted runs and benchmarks](scripted/mod.rs): the frame
//! loop calls the same names and nothing happens.

#![expect(
    clippy::unused_self,
    reason = "each stand-in keeps the signature of the method it replaces"
)]

use eframe::egui::{Context, RawInput};

use super::App;

impl App {
    pub(super) fn apply_smoke(&mut self) {}

    pub(super) fn smoke_action(&mut self, _action: &str) {}

    pub(crate) fn smoke_state(&self) -> String {
        String::new()
    }

    pub(in crate::app) fn inject_scripted_bench_input(_ctx: &Context, _raw_input: &mut RawInput) {}

    pub(in crate::app) fn tick_scripted_benches(&mut self, _ctx: &Context) {}
}
